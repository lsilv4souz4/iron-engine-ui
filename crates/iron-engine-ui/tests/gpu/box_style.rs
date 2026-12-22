//! Component box style on the real GPU — gradients, border styles,
//! colored and inset box shadows on the fast primitive path; filters, blend
//! modes and masks on whole subtrees through the ordered executor; and
//! partial repaint equal to a full repaint, pixel for pixel, with all of it.
//! The output is `Rgba8Unorm`, so bytes are linear values × 255. A missing
//! adapter is an error, never a silent pass.
#![allow(clippy::indexing_slicing)]
use crate::support::gpu::{block_on, gpu_lock, pixel};
use iron_engine_ui::render::{
    encode_flat_frame, encode_flat_frame_damaged, BlendMode, Border, BorderStyle, BoxFilter,
    BoxMask, BoxShadow, BoxStyle, FlatDamage, FlatFrame, Gradient, GroupEffects, OrderedFrame,
    OrderedRenderer, PaintCommand, PrimitiveRenderer, RadialExtent, RadialShape,
};
use iron_engine_ui::{layout::LayoutRect, prelude::gpu::GpuPrimitiveInstance};
use md3_design::color::Argb;
use std::sync::Arc;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const RED: Argb = Argb::from_rgb(255, 0, 0);
const GREEN: Argb = Argb::from_rgb(0, 255, 0);
const BLUE: Argb = Argb::from_rgb(0, 0, 255);
const WHITE_CLEAR: wgpu::Color = wgpu::Color::WHITE;
const BLACK_CLEAR: wgpu::Color = wgpu::Color::BLACK;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

fn gpu() -> Result<Gpu> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = block_on(adapter.request_device(&Default::default()))?;
    Ok(Gpu { device, queue })
}

fn target(device: &wgpu::Device, w: u32, h: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("box style output"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// A bare box: the style fills it.
fn bare(x: f32, y: f32, w: f32, h: f32) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        bounds: [x, y, w, h],
        clip_bounds: [-1e4, -1e4, 2e4, 2e4],
        notch_data: corner_geometry_circular(),
        ..Default::default()
    }
}

/// Circular corners (the theme default is resolved by the paint walk;
/// direct primitives must say it).
fn corner_geometry_circular() -> [f32; 4] {
    [0.0, 0.0, 0.0, -1.0]
}

fn styled(style: &BoxStyle, base: GpuPrimitiveInstance) -> Vec<GpuPrimitiveInstance> {
    let mut out = Vec::new();
    style.paint(base, &mut out);
    out
}

/// Draws `instances` on the flat (fast) path and reads the pixels back.
fn flat(
    gpu: &Gpu,
    size: [u32; 2],
    clear: wgpu::Color,
    instances: &[GpuPrimitiveInstance],
) -> Result<Vec<u8>> {
    let output = target(&gpu.device, size[0], size[1]);
    let mut primitives = PrimitiveRenderer::new(&gpu.device, FORMAT);
    let view = output.create_view(&Default::default());
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encode_flat_frame(
        FlatFrame {
            device: &gpu.device,
            queue: &gpu.queue,
            encoder: &mut encoder,
            view: &view,
            width: size[0],
            height: size[1],
            scale_factor: 1.0,
            clear_color: clear,
            instances,
            text: &[],
            overlay_instances: &[],
            overlay_text: &[],
        },
        &mut primitives,
        None,
        None,
    );
    gpu.queue.submit([encoder.finish()]);
    super::damage::pixels(&gpu.device, &gpu.queue, &output)
}

/// Draws `commands` through the ordered executor.
fn ordered(
    gpu: &Gpu,
    renderer: &mut OrderedRenderer,
    output: &wgpu::Texture,
    clear: wgpu::Color,
    scale: f32,
    commands: &[PaintCommand],
) -> Result<Vec<u8>> {
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    renderer.render(OrderedFrame {
        device: &gpu.device,
        queue: &gpu.queue,
        encoder: &mut encoder,
        output: &output.create_view(&Default::default()),
        size: [output.width(), output.height()],
        scale,
        clear,
        commands,
    })?;
    gpu.queue.submit([encoder.finish()]);
    super::damage::pixels(&gpu.device, &gpu.queue, output)
}

fn ordered_once(
    gpu: &Gpu,
    size: [u32; 2],
    clear: wgpu::Color,
    commands: &[PaintCommand],
) -> Result<Vec<u8>> {
    let output = target(&gpu.device, size[0], size[1]);
    let mut renderer = OrderedRenderer::new(&gpu.device, FORMAT, size, 64 << 20)?;
    ordered(gpu, &mut renderer, &output, clear, 1.0, commands)
}

fn rect(x: f32, y: f32, w: f32, h: f32, color: Argb) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        bg_color: color.to_linear_f32_rgba(),
        ..bare(x, y, w, h)
    }
}

fn paint(primitives: Vec<GpuPrimitiveInstance>) -> PaintCommand {
    PaintCommand::Paint {
        primitives,
        text: vec![],
    }
}

fn group(rect: LayoutRect, effects: GroupEffects, commands: Vec<PaintCommand>) -> PaintCommand {
    PaintCommand::Effects {
        rect,
        effects: Arc::new(effects),
        commands,
    }
}

fn near(value: u8, expected: u8, tolerance: u8) -> bool {
    value.abs_diff(expected) <= tolerance
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn gradient_stops_land_at_known_pixels_without_seams() -> Result<()> {
    let _lock = gpu_lock();
    let gpu = gpu()?;
    // Linear, 90deg (left to right), three stops: two bands.
    let style = BoxStyle::new().background(Gradient::linear(
        90.0,
        [(0.0, RED), (0.5, GREEN), (1.0, BLUE)],
    ));
    let px = flat(
        &gpu,
        [100, 20],
        BLACK_CLEAR,
        &styled(&style, bare(0.0, 0.0, 100.0, 20.0)),
    )?;
    let at = |x| pixel(&px, 100, x, 10);
    assert!(at(0)[0] > 240 && at(0)[1] < 5, "start is red: {:?}", at(0));
    assert!(
        at(50)[1] > 240 && at(50)[0] < 5,
        "middle stop is green: {:?}",
        at(50)
    );
    assert!(
        at(99)[2] > 240 && at(99)[1] < 5,
        "end is blue: {:?}",
        at(99)
    );
    // t = 0.255: k = 0.51 between red and green, mixed in sRGB (linear
    // interpolation would give ~125 / ~130 here).
    let quarter = at(25);
    assert!(
        near(quarter[0], 52, 3) && near(quarter[1], 57, 3),
        "sRGB mix: {quarter:?}"
    );
    // Every pixel is drawn by exactly one band: opaque, no gap, no double
    // coverage at the band boundary.
    for x in 0..100 {
        assert_eq!(at(x)[3], 255, "x={x}: {:?}", at(x));
        assert!(
            at(x)[0] as u32 + at(x)[1] as u32 + at(x)[2] as u32 > 40,
            "gap at {x}"
        );
    }
    assert!(
        at(49)[1].abs_diff(at(50)[1]) <= 3,
        "{:?} {:?}",
        at(49),
        at(50)
    );

    // Radial: a circle out to the closest side, white to black.
    let radial = BoxStyle::new().background(
        Gradient::radial([(0.0, Argb::WHITE), (1.0, Argb::BLACK)])
            .with_shape(RadialShape::Circle)
            .with_extent(RadialExtent::ClosestSide),
    );
    let px = flat(
        &gpu,
        [40, 40],
        wgpu::Color::RED,
        &styled(&radial, bare(0.0, 0.0, 40.0, 40.0)),
    )?;
    assert!(
        pixel(&px, 40, 20, 20)[0] > 225,
        "{:?}",
        pixel(&px, 40, 20, 20)
    );
    assert!(pixel(&px, 40, 39, 20)[1] < 3, "edge is the end stop");
    assert_eq!(
        pixel(&px, 40, 1, 1),
        [0, 0, 0, 255],
        "past the end: last stop"
    );

    // Conic from the top, red to blue: a quarter turn (right middle) is
    // 3/4 red, mixed in sRGB.
    let conic = BoxStyle::new().background(Gradient::conic(0.0, [(0.0, RED), (1.0, BLUE)]));
    let px = flat(
        &gpu,
        [40, 40],
        BLACK_CLEAR,
        &styled(&conic, bare(0.0, 0.0, 40.0, 40.0)),
    )?;
    let right = pixel(&px, 40, 39, 20);
    assert!(near(right[0], 131, 5) && near(right[2], 13, 4), "{right:?}");
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn border_styles_draw_their_patterns() -> Result<()> {
    let _lock = gpu_lock();
    let gpu = gpu()?;
    let box_with = |style: BorderStyle, width: f32| {
        let s = BoxStyle::new()
            .background(Argb::WHITE)
            .border(Border::new(width, Argb::BLACK).with_style(style));
        styled(&s, bare(0.0, 0.0, 100.0, 60.0))
    };
    // Dashed, 2 dp: the centerline perimeter is 312 dp, so 26 periods of
    // 12 dp (6 on, 6 off), with a dash centered on the start of the top edge.
    let dashed = box_with(BorderStyle::Dashed, 2.0);
    assert_eq!(
        dashed.len(),
        1,
        "a dashed border on a solid box is one instance"
    );
    let px = flat(&gpu, [100, 60], WHITE_CLEAR, &dashed)?;
    // s = x - 0.5 along the top edge; the dash centered on s = 0 covers
    // s in [-3, 3): x + 2.5 in [0, 6) modulo 12.
    for x in 0..100u32 {
        let r = pixel(&px, 100, x, 1)[0];
        if (2..98).contains(&x) {
            assert_eq!(r == 0, (x + 2) % 12 < 6, "x={x}: {r}");
        }
    }
    // The inside stays the background.
    assert_eq!(pixel(&px, 100, 50, 30), [255, 255, 255, 255]);

    // Dotted, 4 dp: 38 dots of period 8 dp around the perimeter.
    let px = flat(
        &gpu,
        [100, 60],
        WHITE_CLEAR,
        &box_with(BorderStyle::Dotted, 4.0),
    )?;
    let dark: Vec<bool> = (20..80).map(|x| pixel(&px, 100, x, 2)[0] < 128).collect();
    let dots = dark.windows(2).filter(|w| !w[0] && w[1]).count();
    assert!((6..=9).contains(&dots), "{dots} dots in 60 dp");

    // Double, 6 dp: two 2 dp lines with a 2 dp gap.
    let px = flat(
        &gpu,
        [100, 60],
        WHITE_CLEAR,
        &box_with(BorderStyle::Double, 6.0),
    )?;
    assert!(pixel(&px, 100, 50, 0)[0] < 30, "outer line");
    assert!(pixel(&px, 100, 50, 3)[0] > 225, "gap between the lines");
    assert!(pixel(&px, 100, 50, 5)[0] < 30, "inner line");
    assert!(pixel(&px, 100, 50, 7)[0] > 225, "background");
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn inset_and_colored_shadows_stay_on_their_side_of_the_box() -> Result<()> {
    let _lock = gpu_lock();
    let gpu = gpu()?;
    // Hard inset shadow with a 10 dp spread: a 10 dp black ring inside.
    let ring = BoxStyle::new().background(Argb::WHITE).shadow(
        BoxShadow::new(0.0, 0.0, 0.0, Argb::BLACK)
            .with_spread(10.0)
            .inset(),
    );
    let gray = wgpu::Color {
        r: 0.5,
        g: 0.5,
        b: 0.5,
        a: 1.0,
    };
    let px = flat(
        &gpu,
        [100, 100],
        gray,
        &styled(&ring, bare(10.0, 10.0, 80.0, 80.0)),
    )?;
    assert_eq!(pixel(&px, 100, 15, 50)[..3], [0, 0, 0], "inside the ring");
    assert_eq!(pixel(&px, 100, 19, 50)[..3], [0, 0, 0], "ring edge");
    assert_eq!(pixel(&px, 100, 50, 50), [255, 255, 255, 255], "center");
    assert_eq!(
        pixel(&px, 100, 5, 50),
        [127, 127, 127, 255],
        "outside: untouched"
    );

    // Blurred inset: darkest at the edge, fading towards the center.
    let soft = BoxStyle::new()
        .background(Argb::WHITE)
        .shadow(BoxShadow::new(0.0, 0.0, 16.0, Argb::BLACK).inset());
    let px = flat(
        &gpu,
        [100, 100],
        gray,
        &styled(&soft, bare(10.0, 10.0, 80.0, 80.0)),
    )?;
    let r = |x| pixel(&px, 100, x, 50)[0];
    assert!(
        r(10) < r(16) && r(16) < r(24) && r(24) < r(50),
        "{} {} {} {}",
        r(10),
        r(16),
        r(24),
        r(50)
    );

    // A red outer shadow, offset (8, 8), under a half-transparent blue box:
    // visible outside the box, never under it (CSS clips it to the outside).
    let lifted = BoxStyle::new()
        .background(Argb::from_argb(128, 0, 0, 255))
        .shadow(BoxShadow::new(8.0, 8.0, 0.0, RED));
    let instances = styled(&lifted, bare(10.0, 10.0, 40.0, 40.0));
    let px = flat(&gpu, [70, 70], WHITE_CLEAR, &instances)?;
    let outside = pixel(&px, 70, 54, 30);
    assert!(outside[0] > 250 && outside[1] < 5, "shadow: {outside:?}");
    let under = pixel(&px, 70, 30, 30);
    assert!(under[1] > 100, "no shadow under the box: {under:?}");
    // The damage bounds cover the offset shadow.
    assert!(instances[0].shadow_margin() >= 8.0);
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn a_grayscale_filter_applies_to_the_whole_subtree() -> Result<()> {
    let _lock = gpu_lock();
    let gpu = gpu()?;
    let commands = vec![
        paint(vec![rect(0.0, 0.0, 64.0, 64.0, BLUE)]),
        group(
            LayoutRect::new(8.0, 8.0, 48.0, 48.0),
            GroupEffects {
                filters: vec![BoxFilter::Grayscale(1.0)],
                ..Default::default()
            },
            vec![
                paint(vec![rect(8.0, 12.0, 24.0, 44.0, RED)]),
                paint(vec![rect(32.0, 12.0, 24.0, 44.0, GREEN)]),
            ],
        ),
    ];
    let px = ordered_once(&gpu, [64, 64], WHITE_CLEAR, &commands)?;
    // CSS grayscale of sRGB red: 0.2126 in sRGB, ~9.5 linear bytes.
    let red = pixel(&px, 64, 16, 30);
    assert!(
        red[0] == red[1] && red[1] == red[2] && (7..=12).contains(&red[0]),
        "{red:?}"
    );
    // Green: 0.7152 sRGB, ~120 linear.
    let green = pixel(&px, 64, 44, 30);
    assert!(
        green[0] == green[2] && near(green[1], 120, 3) && near(green[0], 120, 3),
        "{green:?}"
    );
    // The backdrop is not part of the group, even inside its box.
    assert_eq!(pixel(&px, 64, 2, 2), [0, 0, 255, 255]);
    assert_eq!(pixel(&px, 64, 10, 9), [0, 0, 255, 255]);

    // A blur spreads the subtree past its edge, and only so far.
    let blurred = vec![group(
        LayoutRect::new(16.0, 16.0, 32.0, 32.0),
        GroupEffects {
            filters: vec![BoxFilter::Blur(3.0)],
            ..Default::default()
        },
        vec![paint(vec![rect(16.0, 16.0, 32.0, 32.0, Argb::BLACK)])],
    )];
    let px = ordered_once(&gpu, [64, 64], WHITE_CLEAR, &blurred)?;
    let r = |x| pixel(&px, 64, x, 32)[0];
    assert!(r(32) < 5, "center stays black: {}", r(32));
    assert!(r(15) > 20 && r(15) < 235, "the edge is soft: {}", r(15));
    assert!(r(13) > r(15) && r(17) < r(15), "monotonic fall-off");
    assert_eq!(r(4), 255, "beyond 3σ: untouched");
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn blend_multiply_combines_the_subtree_with_what_is_below() -> Result<()> {
    let _lock = gpu_lock();
    let gpu = gpu()?;
    let yellow = Argb::from_rgb(255, 255, 0);
    let cyan = Argb::from_rgb(0, 255, 255);
    let commands = vec![
        paint(vec![rect(0.0, 0.0, 32.0, 64.0, yellow)]),
        group(
            LayoutRect::new(16.0, 16.0, 32.0, 32.0),
            GroupEffects {
                blend: BlendMode::Multiply,
                ..Default::default()
            },
            vec![paint(vec![rect(16.0, 16.0, 32.0, 32.0, cyan)])],
        ),
    ];
    let px = ordered_once(&gpu, [64, 64], WHITE_CLEAR, &commands)?;
    assert_eq!(pixel(&px, 64, 20, 30), [0, 255, 0, 255], "cyan × yellow");
    assert_eq!(pixel(&px, 64, 40, 30), [0, 255, 255, 255], "cyan × white");
    assert_eq!(
        pixel(&px, 64, 5, 5),
        [255, 255, 0, 255],
        "outside the group"
    );
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn masks_clip_the_subtree_to_their_shape() -> Result<()> {
    let _lock = gpu_lock();
    let gpu = gpu()?;
    let masked = |mask: BoxMask| {
        vec![group(
            LayoutRect::new(0.0, 0.0, 64.0, 64.0),
            GroupEffects {
                mask: Some(mask),
                ..Default::default()
            },
            vec![paint(vec![rect(0.0, 0.0, 64.0, 64.0, RED)])],
        )]
    };
    let red = [255, 0, 0, 255];
    let white = [255, 255, 255, 255];
    let px = ordered_once(&gpu, [64, 64], WHITE_CLEAR, &masked(BoxMask::Ellipse))?;
    assert_eq!(pixel(&px, 64, 32, 32), red);
    assert_eq!(pixel(&px, 64, 32, 2), red, "top of the ellipse");
    assert_eq!(pixel(&px, 64, 3, 3), white, "corner outside the ellipse");
    assert_eq!(pixel(&px, 64, 60, 5), white);
    // Anti-aliased edge: somewhere between.
    let edge = (0..32)
        .map(|x| pixel(&px, 64, x, 8)[1])
        .any(|g| g > 10 && g < 245);
    assert!(edge, "the ellipse edge is anti-aliased");

    let px = ordered_once(
        &gpu,
        [64, 64],
        WHITE_CLEAR,
        &masked(BoxMask::RoundedRect(
            iron_engine_ui::design::tokens::CornerRadius4::all(16.0),
        )),
    )?;
    assert_eq!(pixel(&px, 64, 1, 1), white, "rounded corner");
    assert_eq!(pixel(&px, 64, 1, 32), red, "straight side");

    let mut triangle = iron_engine_ui::render::Path2D::new();
    triangle
        .move_to(0.0, 0.0)
        .line_to(64.0, 0.0)
        .line_to(0.0, 64.0)
        .close();
    let px = ordered_once(
        &gpu,
        [64, 64],
        WHITE_CLEAR,
        &masked(BoxMask::path(&triangle)),
    )?;
    assert_eq!(pixel(&px, 64, 10, 10), red, "inside the path");
    assert_eq!(pixel(&px, 64, 54, 54), white, "outside the path");

    // The mask follows the transform of the group: scaled 2x, a 32 dp
    // ellipse covers the 64 px target.
    let scaled = vec![PaintCommand::Transform {
        matrix: iron_engine_ui::render::Affine2::scale(2.0, 2.0),
        // The clip is in the space before the transform.
        clip: LayoutRect::new(0.0, 0.0, 64.0, 64.0),
        opacity: 1.0,
        commands: vec![group(
            LayoutRect::new(0.0, 0.0, 32.0, 32.0),
            GroupEffects {
                mask: Some(BoxMask::Ellipse),
                ..Default::default()
            },
            vec![paint(vec![rect(0.0, 0.0, 32.0, 32.0, RED)])],
        )],
    }];
    let px = ordered_once(&gpu, [64, 64], WHITE_CLEAR, &scaled)?;
    assert_eq!(pixel(&px, 64, 32, 32), red);
    assert_eq!(pixel(&px, 64, 32, 2), red);
    assert_eq!(pixel(&px, 64, 3, 3), white);
    Ok(())
}

/// A scene with every feature: a gradient card with a colored shadow, a
/// dashed box, an inset shadow and three effect groups (grayscale + mask,
/// blur, multiply). `step` moves or recolors one thing at a time.
fn rich_scene(step: usize) -> Vec<PaintCommand> {
    let card = BoxStyle::new()
        .background(Gradient::linear(
            135.0,
            [(0.0, RED), (0.6, GREEN), (1.0, BLUE)],
        ))
        .corner_radius(10.0)
        .shadow(BoxShadow::new(
            4.0,
            6.0,
            10.0,
            Argb::from_argb(160, 0, 0, 0),
        ));
    let card_x = if step >= 3 { 22.0 } else { 14.0 };
    let dashed_color = if step >= 2 { BLUE } else { Argb::BLACK };
    let dashed = BoxStyle::new()
        .background(Argb::from_rgb(250, 240, 200))
        .border(Border::new(2.0, dashed_color).with_style(BorderStyle::Dashed))
        .shadow(BoxShadow::new(0.0, 2.0, 6.0, Argb::from_argb(120, 0, 0, 0)).inset());
    let inner_y = if step >= 1 { 104.0 } else { 96.0 };
    let mut base = styled(&card, bare(card_x, 12.0, 70.0, 50.0));
    base.extend(styled(&dashed, bare(110.0, 14.0, 60.0, 44.0)));
    vec![
        paint(vec![rect(
            0.0,
            0.0,
            192.0,
            160.0,
            Argb::from_rgb(230, 230, 240),
        )]),
        paint(base),
        group(
            LayoutRect::new(10.0, 80.0, 60.0, 60.0),
            GroupEffects {
                filters: vec![BoxFilter::Grayscale(1.0)],
                mask: Some(BoxMask::Ellipse),
                ..Default::default()
            },
            vec![
                paint(vec![rect(10.0, 80.0, 60.0, 60.0, RED)]),
                paint(vec![rect(20.0, inner_y, 30.0, 20.0, GREEN)]),
            ],
        ),
        group(
            LayoutRect::new(90.0, 90.0, 40.0, 40.0),
            GroupEffects {
                filters: vec![BoxFilter::Blur(2.0)],
                ..Default::default()
            },
            vec![paint(vec![rect(
                if step >= 4 { 96.0 } else { 90.0 },
                90.0,
                40.0,
                40.0,
                Argb::BLACK,
            )])],
        ),
        group(
            LayoutRect::new(140.0, 90.0, 40.0, 40.0),
            GroupEffects {
                blend: BlendMode::Multiply,
                opacity: 0.8,
                ..Default::default()
            },
            vec![paint(vec![rect(
                140.0,
                90.0,
                40.0,
                40.0,
                Argb::from_rgb(0, 200, 255),
            )])],
        ),
    ]
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn partial_repaint_equals_full_repaint_with_box_styles() -> Result<()> {
    let _lock = gpu_lock();
    let gpu = gpu()?;
    let size = [192, 160];
    let full_out = target(&gpu.device, size[0], size[1]);
    let partial_out = target(&gpu.device, size[0], size[1]);
    let mut full = OrderedRenderer::new(&gpu.device, FORMAT, size, 64 << 20)?;
    full.set_damage_cache_enabled(false);
    let mut partial = OrderedRenderer::new(&gpu.device, FORMAT, size, 64 << 20)?;
    let mut partial_frames = 0;
    // 0 mount, 1 move inside a masked group, 2 recolor the dashed border,
    // 3 move the shadowed gradient card, 4 move inside the blurred group,
    // 5 no change.
    for step in [0, 1, 2, 3, 4, 4] {
        let scene = rich_scene(step);
        let a = ordered(&gpu, &mut full, &full_out, WHITE_CLEAR, 1.0, &scene)?;
        let b = ordered(&gpu, &mut partial, &partial_out, WHITE_CLEAR, 1.0, &scene)?;
        let stats = partial.last_frame_stats();
        if stats.partial_repaint || stats.scene_reused {
            partial_frames += 1;
        }
        let differing = a.chunks(4).zip(b.chunks(4)).filter(|(p, q)| p != q).count();
        assert_eq!(
            differing, 0,
            "step {step}: {differing} pixels differ ({stats:?})"
        );
    }
    assert!(
        partial_frames >= 4,
        "partial repaint was used: {partial_frames}"
    );

    // The flat path's partial repaint with styled instances (gradient bands,
    // colored shadow, dashed border, inset shadow) moving and recoloring.
    let flat_scene = |step: usize| {
        let mut list = vec![rect(0.0, 0.0, 192.0, 160.0, Argb::from_rgb(240, 240, 240))];
        if let PaintCommand::Paint { primitives, .. } = &rich_scene(step)[1] {
            list.extend_from_slice(primitives);
        }
        list
    };
    let full_out = target(&gpu.device, size[0], size[1]);
    let partial_out = target(&gpu.device, size[0], size[1]);
    let mut full_prims = PrimitiveRenderer::new(&gpu.device, FORMAT);
    let mut partial_prims = PrimitiveRenderer::new(&gpu.device, FORMAT);
    let mut damage = FlatDamage::new();
    let mut partial_frames = 0;
    for step in [0, 2, 3, 3] {
        let instances = flat_scene(step);
        for (out, prims, damaged) in [
            (&full_out, &mut full_prims, false),
            (&partial_out, &mut partial_prims, true),
        ] {
            let view = out.create_view(&Default::default());
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            let frame = FlatFrame {
                device: &gpu.device,
                queue: &gpu.queue,
                encoder: &mut encoder,
                view: &view,
                width: size[0],
                height: size[1],
                scale_factor: 1.0,
                clear_color: WHITE_CLEAR,
                instances: &instances,
                text: &[],
                overlay_instances: &[],
                overlay_text: &[],
            };
            if damaged {
                let stats = encode_flat_frame_damaged(frame, out, &mut damage, prims, None, None);
                if stats.repainted_pixels < u64::from(size[0] * size[1]) {
                    partial_frames += 1;
                }
            } else {
                encode_flat_frame(frame, prims, None, None);
            }
            gpu.queue.submit([encoder.finish()]);
        }
        let a = super::damage::pixels(&gpu.device, &gpu.queue, &full_out)?;
        let b = super::damage::pixels(&gpu.device, &gpu.queue, &partial_out)?;
        let differing = a.chunks(4).zip(b.chunks(4)).filter(|(p, q)| p != q).count();
        assert_eq!(differing, 0, "flat step {step}: {differing} pixels differ");
    }
    assert!(
        partial_frames >= 2,
        "flat partial repaint was used: {partial_frames}"
    );
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn unstyled_and_plain_styled_boxes_draw_the_same_pixels() -> Result<()> {
    let _lock = gpu_lock();
    let gpu = gpu()?;
    let base = GpuPrimitiveInstance {
        bg_color: [0.9, 0.85, 1.0, 1.0],
        corner_radii: [12.0; 4],
        border_color: [0.2, 0.2, 0.3, 1.0],
        notch_data: [0.0, 0.0, 1.0, -1.0],
        ..bare(12.0, 10.0, 60.0, 40.0)
    }
    .with_elevation(iron_engine_ui::design::tokens::Elevation::Level3);
    let plain = flat(&gpu, [90, 70], WHITE_CLEAR, &[base])?;
    for style in [
        BoxStyle::new(),
        BoxStyle::new().filter(BoxFilter::Sepia(1.0)),
    ] {
        let px = flat(&gpu, [90, 70], WHITE_CLEAR, &styled(&style, base))?;
        assert_eq!(px, plain);
    }
    Ok(())
}

/// The widgets: a container's box style paints on the fast path, and its
/// subtree effects wrap the children in one group the GPU filters as a whole.
mod widgets {
    use super::{gpu, near, ordered, target, Result, BLUE, FORMAT, RED, WHITE_CLEAR};
    use crate::support::gpu::{gpu_lock, pixel};
    use iron_engine_ui::core::{
        interaction::WidgetHitBox,
        widget::{render_widget_tree, RenderOutput},
    };
    use iron_engine_ui::layout::LayoutEngine;
    use iron_engine_ui::prelude::gpu::*;
    use iron_engine_ui::prelude::*;
    use iron_engine_ui::render::{OrderedRenderer, PaintCommand};

    struct Painted {
        flat: Vec<GpuPrimitiveInstance>,
        scene: Vec<PaintCommand>,
    }

    fn paint(root: &mut Box<dyn Widget>, ordered: bool) -> Painted {
        let theme = ThemeManager::default();
        let ctx = CssContext::new(64.0, 64.0);
        let mut engine = LayoutEngine::new();
        let (mut p, mut t, mut op, mut ot) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut hits: Vec<WidgetHitBox> = Vec::new();
        let mut boxes = LayoutBoxes::default();
        let (mut scene, mut overlays) = (Vec::new(), Vec::new());
        let mut out = RenderOutput::new(&mut p, &mut t, &mut op, &mut ot, &mut hits, &mut boxes);
        if ordered {
            out.scene = Some(&mut scene);
            out.overlay_scene = Some(&mut overlays);
        }
        render_widget_tree(root, &mut engine, &ctx, &theme, 64.0, 64.0, &mut out);
        Painted { flat: p, scene }
    }

    fn sized(w: f32, h: f32) -> FlexDivStyle {
        FlexDivStyle::col()
            .with_width(CssValue::Px(w))
            .with_height(CssValue::Px(h))
    }

    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "needs a GPU device; these tests cannot open one on wasm32"
    )]
    fn styled_widgets_paint_on_the_fast_path_and_group_their_subtree() -> Result<()> {
        let _lock = gpu_lock();
        // Fast path: a gradient container stays flat (no ordered paint).
        let mut flat_root: Box<dyn Widget> = Box::new(
            FlexContainer::new(sized(64.0, 64.0)).with_box_style(
                BoxStyle::new()
                    .background(Gradient::linear(90.0, [(0.0, RED), (1.0, BLUE)]))
                    .border(
                        Border::new(1.0, md3_design::color::Argb::BLACK)
                            .with_style(BorderStyle::Dotted),
                    ),
            ),
        );
        assert!(!flat_root.requires_ordered_paint());
        let painted = paint(&mut flat_root, false);
        assert_eq!(
            painted
                .flat
                .iter()
                .filter(|p| p.mode() == GpuPrimitiveInstance::MODE_LINEAR)
                .count(),
            1
        );
        assert!(painted
            .flat
            .iter()
            .any(|p| p.style_flags() == GpuPrimitiveInstance::BORDER_DOTTED));

        // Surface and card: what the style leaves unset keeps the widget's
        // own look; MD3 elevation stays in the same instance.
        let mut surface: Box<dyn Widget> = Box::new(
            Md3Surface::default()
                .with_style(
                    iron_engine_ui::design::app_style::StyleOverride::NONE
                        .elevation(iron_engine_ui::design::tokens::Elevation::Level2),
                )
                .with_box_style(
                    BoxStyle::new().border(
                        Border::new(2.0, md3_design::color::Argb::BLACK)
                            .with_style(BorderStyle::Dashed),
                    ),
                ),
        );
        let painted = paint(&mut surface, false);
        assert_eq!(painted.flat.len(), 1);
        assert!(painted.flat[0].shadow_data[3] > 0.0);
        assert_eq!(
            painted.flat[0].style_flags(),
            GpuPrimitiveInstance::BORDER_DASHED
        );

        // Subtree effects: the container and its card are one grayscale group.
        let card = Md3Card::new(CardVariant::Filled)
            .with_layout_style(sized(32.0, 32.0))
            .with_box_style(BoxStyle::new().background(RED).no_shadow());
        let mut root: Box<dyn Widget> = Box::new(
            FlexContainer::new(sized(64.0, 64.0))
                .with_box_style(
                    BoxStyle::new()
                        .background(BLUE)
                        .filter(BoxFilter::Grayscale(1.0)),
                )
                .with_child(card),
        );
        assert!(root.requires_ordered_paint());
        let painted = paint(&mut root, true);
        let groups: Vec<_> = painted
            .scene
            .iter()
            .filter_map(|c| match c {
                PaintCommand::Effects { commands, .. } => Some(commands.len()),
                _ => None,
            })
            .collect();
        assert_eq!(groups.len(), 1, "one group: {:?}", painted.scene);
        assert!(groups[0] >= 2, "the container and its card are inside");

        let gpu = gpu()?;
        let output = target(&gpu.device, 64, 64);
        let mut renderer = OrderedRenderer::new(&gpu.device, FORMAT, [64, 64], 64 << 20)?;
        let px = ordered(
            &gpu,
            &mut renderer,
            &output,
            WHITE_CLEAR,
            1.0,
            &painted.scene,
        )?;
        let card = pixel(&px, 64, 16, 16);
        assert!(
            card[0] == card[1] && card[1] == card[2] && near(card[0], 9, 3),
            "{card:?}"
        );
        let container = pixel(&px, 64, 50, 50);
        assert!(
            container[0] == container[2] && container[0] <= 3,
            "{container:?}"
        );
        Ok(())
    }
}

/// The focus ring of a filled shape in the focus color sits outside it, as
/// `FocusRing::outside` draws it: 2 dp gap, then a 2 dp stroke inside a rect
/// 4 dp larger, corners 4 dp. The stroke is visible on the background; the
/// gap is background; the shape keeps its fill. A ring drawn inside the shape
/// (the old placement) would be the fill's own color and show nothing.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn a_focus_ring_outside_a_filled_shape_shows_on_the_background() -> Result<()> {
    let _lock = gpu_lock();
    let gpu = gpu()?;
    let fill = rect(30.0, 30.0, 40.0, 20.0, BLUE);
    let ring = GpuPrimitiveInstance {
        bounds: [26.0, 26.0, 48.0, 28.0],
        clip_bounds: [-1e4, -1e4, 2e4, 2e4],
        corner_radii: [4.0; 4],
        border_color: BLUE.to_linear_f32_rgba(),
        notch_data: [0.0, 0.0, 2.0, 0.0],
        ..Default::default()
    };
    let px = flat(&gpu, [100, 100], WHITE_CLEAR, &[fill, ring])?;
    let expect = |x: u32, y: u32, want: [u8; 4], what: &str| {
        let got = pixel(&px, 100, x, y);
        assert!(
            (0..3).all(|c| near(got[c], want[c], 2)),
            "{what} at ({x},{y}): {got:?}, expected {want:?}"
        );
    };
    // Stroke: columns 26 and 27 (left), rows 26 and 27 (top).
    expect(26, 40, [0, 0, 255, 255], "left stroke");
    expect(27, 40, [0, 0, 255, 255], "left stroke");
    expect(40, 26, [0, 0, 255, 255], "top stroke");
    // Gap of 2 dp between the stroke and the shape: background.
    expect(28, 40, [255, 255, 255, 255], "left gap");
    expect(40, 28, [255, 255, 255, 255], "top gap");
    // Outside the ring: background. The shape keeps its fill.
    expect(25, 40, [255, 255, 255, 255], "outside the ring");
    expect(30, 40, [0, 0, 255, 255], "shape fill");
    Ok(())
}

/// Dashed and dotted borders go around four corners of different radii,
/// and soft shadows (elevation, colored with spread, inset) reach past and
/// into their box: the parts of the primitive shader that pick a corner or
/// a shadow layer.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn patterned_borders_turn_every_corner_and_soft_shadows_spread() -> Result<()> {
    let _lock = gpu_lock();
    let gpu = gpu()?;
    let radii = [4.0, 12.0, 20.0, 28.0];
    let rounded = |x: f32, y: f32| GpuPrimitiveInstance {
        corner_radii: radii,
        ..bare(x, y, 100.0, 70.0)
    };
    let bordered = |style: BorderStyle, width: f32| {
        BoxStyle::new()
            .background(Argb::WHITE)
            .border(Border::new(width, Argb::BLACK).with_style(style))
    };
    let mut instances = styled(&bordered(BorderStyle::Dashed, 3.0), rounded(10.0, 10.0));
    instances.extend(styled(
        &bordered(BorderStyle::Dotted, 4.0),
        rounded(130.0, 10.0),
    ));
    instances.push(
        GpuPrimitiveInstance {
            bg_color: [1.0, 1.0, 1.0, 1.0],
            ..rounded(10.0, 110.0)
        }
        .with_elevation(iron_engine_ui::design::tokens::Elevation::Level4),
    );
    let glow = BoxStyle::new()
        .background(Argb::WHITE)
        .shadow(BoxShadow::new(4.0, 6.0, 8.0, BLUE).with_spread(3.0))
        .shadow(BoxShadow::new(0.0, 0.0, 6.0, RED).with_spread(2.0).inset());
    instances.extend(styled(&glow, rounded(130.0, 110.0)));
    let px = flat(&gpu, [240, 200], WHITE_CLEAR, &instances)?;
    let dark = |x0: u32, y0: u32| {
        (0..24u32)
            .flat_map(|y| (0..24u32).map(move |x| (x, y)))
            .filter(|(x, y)| pixel(&px, 240, x0 + x, y0 + y)[0] < 128)
            .count()
    };
    for (name, left) in [("dashed", 10u32), ("dotted", 130)] {
        for (corner, x0, y0) in [
            ("top left", left, 10u32),
            ("top right", left + 76, 10),
            ("bottom right", left + 76, 56),
            ("bottom left", left, 56),
        ] {
            let painted = dark(x0, y0);
            assert!(
                (4..300).contains(&painted),
                "{name} border, {corner} corner: {painted} dark pixels of 576"
            );
        }
        assert_eq!(pixel(&px, 240, left + 50, 45), [255, 255, 255, 255]);
    }
    // Elevation: the shadow shows below the box, not above it.
    let below = pixel(&px, 240, 60, 184);
    let above = pixel(&px, 240, 60, 106);
    assert!(below[0] < 250 && below[0] < above[0], "{below:?} {above:?}");
    // Colored shadow, moved right and down: blue past the bottom right, and
    // the red inset just inside the edge.
    let past = pixel(&px, 240, 236, 150);
    assert!(past[2] > past[0], "outer shadow: {past:?}");
    let inside = pixel(&px, 240, 133, 145);
    assert!(inside[0] > inside[2], "inset shadow: {inside:?}");
    Ok(())
}
