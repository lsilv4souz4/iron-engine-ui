//! `Md3Image` fills its parent's space and
//! accepts `object-fit` (`ScaleDown`) and `object-position` (`ImageAlignment`).

use iron_engine_ui::core::interaction::WidgetHitBox;
use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::core::widget::RenderOutput;
use iron_engine_ui::css::flexbox::FlexDivStyle;
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::layout::{LayoutEngine, LayoutRect};
use iron_engine_ui::prelude::gpu::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::{PaintCommand, TextureHandle};
use iron_engine_ui::widgets::{fit_rect, fit_rect_aligned, ImageSource, Md3Image};
use std::collections::HashMap;

/// Mounts a widget tree on a 400x300 viewport and collects the paint commands
/// and the layout box of each widget.
#[derive(Default)]
struct Frame {
    engine: LayoutEngine,
    p: Vec<GpuPrimitiveInstance>,
    text: Vec<TextDrawCommand>,
    op: Vec<GpuPrimitiveInstance>,
    ot: Vec<TextDrawCommand>,
    scene: Vec<PaintCommand>,
    hits: Vec<WidgetHitBox>,
    boxes: HashMap<WidgetId, LayoutRect>,
}

impl Frame {
    fn draw(&mut self, root: &mut Box<dyn Widget>) {
        self.scene.clear();
        let mut out = RenderOutput::new(
            &mut self.p,
            &mut self.text,
            &mut self.op,
            &mut self.ot,
            &mut self.hits,
            &mut self.boxes,
        );
        out.scene = Some(&mut self.scene);
        render_widget_tree(
            root,
            &mut self.engine,
            &CssContext::new(400.0, 300.0),
            &ThemeManager::default(),
            400.0,
            300.0,
            &mut out,
        );
    }
}

/// Mounts `root`, lets texture and decode work settle, and paints once more.
fn mount(root: &mut Box<dyn Widget>) -> Frame {
    let mut f = Frame::default();
    f.draw(root);
    // Premultiply runs on the compute executor: wait for it instead of
    // assuming it beats one tick (it did not once theming got faster).
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        root.tick(0.0);
        f.draw(root);
        if first_texture(&f.scene).is_ok() || std::time::Instant::now() > deadline {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    f
}

/// Destination rect and clip shape of the first external texture in `commands`.
fn first_texture(commands: &[PaintCommand]) -> Result<(LayoutRect, LayoutRect), String> {
    for c in commands {
        if let PaintCommand::ExternalTexture { rect, shape, .. } = c {
            return Ok((*rect, *shape));
        }
    }
    Err("no external texture in the scene".into())
}

fn fixed(width: f32, height: f32) -> FlexDivStyle {
    FlexDivStyle::col()
        .with_width(CssValue::Dp(width))
        .with_height(CssValue::Dp(height))
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> LayoutRect {
    LayoutRect::new(x, y, w, h)
}

// ----------------------------------------------------------- geometry

#[test]
fn fit_geometry_for_a_200x100_image_in_a_100x100_box() {
    let b = rect(10.0, 20.0, 100.0, 100.0);
    let c = ImageAlignment::CENTER;
    assert_eq!(fit_rect_aligned(Fit::Fill, c, b, 200.0, 100.0), b);
    assert_eq!(
        fit_rect_aligned(Fit::Contain, c, b, 200.0, 100.0),
        rect(10.0, 45.0, 100.0, 50.0)
    );
    assert_eq!(
        fit_rect_aligned(Fit::Cover, c, b, 200.0, 100.0),
        rect(-40.0, 20.0, 200.0, 100.0)
    );
    assert_eq!(
        fit_rect_aligned(Fit::None, c, b, 200.0, 100.0),
        rect(-40.0, 20.0, 200.0, 100.0)
    );
    // The same geometry through the centered helper.
    assert_eq!(
        fit_rect(Fit::Contain, b, 200.0, 100.0),
        rect(10.0, 45.0, 100.0, 50.0)
    );
}

#[test]
fn scale_down_is_contain_for_big_images_and_natural_size_for_small_ones() {
    let b = rect(10.0, 20.0, 100.0, 100.0);
    let c = ImageAlignment::CENTER;
    assert_eq!(
        fit_rect_aligned(Fit::ScaleDown, c, b, 400.0, 200.0),
        fit_rect_aligned(Fit::Contain, c, b, 400.0, 200.0),
        "a big image is contained"
    );
    assert_eq!(
        fit_rect_aligned(Fit::ScaleDown, c, b, 400.0, 200.0),
        rect(10.0, 45.0, 100.0, 50.0)
    );
    // 40x20 fits: natural size, not enlarged, centered.
    assert_eq!(
        fit_rect_aligned(Fit::ScaleDown, c, b, 40.0, 20.0),
        rect(40.0, 60.0, 40.0, 20.0)
    );
}

#[test]
fn alignment_moves_the_cropped_or_letterboxed_part() {
    let b = rect(10.0, 20.0, 100.0, 100.0);
    // Cover 200x100: the free space is horizontal (-100).
    assert_eq!(
        fit_rect_aligned(Fit::Cover, ImageAlignment::TOP_LEFT, b, 200.0, 100.0).x,
        10.0
    );
    assert_eq!(
        fit_rect_aligned(Fit::Cover, ImageAlignment::BOTTOM_RIGHT, b, 200.0, 100.0).x,
        -90.0
    );
    // Contain 100x50: the free space is vertical (50).
    assert_eq!(
        fit_rect_aligned(Fit::Contain, ImageAlignment::TOP_LEFT, b, 200.0, 100.0).y,
        20.0
    );
    assert_eq!(
        fit_rect_aligned(Fit::Contain, ImageAlignment::BOTTOM_RIGHT, b, 200.0, 100.0).y,
        70.0
    );
}

#[test]
fn alignment_fractions_are_clamped_and_non_finite_is_center() {
    let high = ImageAlignment::new(2.0, -1.0);
    assert_eq!((high.x, high.y), (1.0, 0.0));
    let nan = ImageAlignment::new(f32::NAN, f32::INFINITY);
    assert_eq!((nan.x, nan.y), (0.5, 0.5));
    assert_eq!(ImageAlignment::default(), ImageAlignment::CENTER);
}

#[test]
fn zero_size_bounds_or_image_give_the_default_rect() {
    let b = rect(10.0, 20.0, 100.0, 100.0);
    let zero = LayoutRect::default();
    assert_eq!(
        fit_rect_aligned(Fit::Cover, ImageAlignment::CENTER, zero, 100.0, 100.0),
        zero
    );
    assert_eq!(fit_rect(Fit::Contain, b, 0.0, 10.0), zero);
    assert_eq!(fit_rect(Fit::Contain, b, 10.0, 0.0), zero);
    assert_eq!(fit_rect(Fit::ScaleDown, b, -1.0, 10.0), zero);
}

// ----------------------------------------------------------- layout and paint

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn fill_parent_takes_the_parent_box_not_the_intrinsic_size() -> Result<(), String> {
    let img = Md3Image::new(ImageSource::rgba(4, 2, vec![255u8; 32])).fill_parent();
    let id = img.id;
    let mut root: Box<dyn Widget> =
        Box::new(FlexContainer::new(fixed(300.0, 150.0)).with_child(img));
    let f = mount(&mut root);
    let layout = f
        .boxes
        .get(&id)
        .copied()
        .ok_or("the image has no layout box")?;
    assert_eq!((layout.width, layout.height), (300.0, 150.0));
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn fill_parent_fills_when_the_intrinsic_size_is_zero() -> Result<(), String> {
    let img = Md3Image::new(ImageSource::rgba(0, 0, Vec::<u8>::new())).fill_parent();
    let id = img.id;
    let mut root: Box<dyn Widget> =
        Box::new(FlexContainer::new(fixed(300.0, 150.0)).with_child(img));
    let f = mount(&mut root);
    let layout = f
        .boxes
        .get(&id)
        .copied()
        .ok_or("the image has no layout box")?;
    assert_eq!((layout.width, layout.height), (300.0, 150.0));
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn fill_parent_with_a_texture_source_contains_a_4x2_texture() -> Result<(), String> {
    let texture = TextureHandle::create(4, 2, vec![255u8; 32]).map_err(|e| format!("{e:?}"))?;
    let img = Md3Image::new(ImageSource::Texture(texture))
        .fill_parent()
        .with_fit(Fit::Contain);
    let mut root: Box<dyn Widget> =
        Box::new(FlexContainer::new(fixed(300.0, 150.0)).with_child(img));
    let f = mount(&mut root);
    let (drawn, shape) = first_texture(&f.scene)?;
    assert_eq!(shape, rect(0.0, 0.0, 300.0, 150.0), "shape = widget box");
    assert_eq!(
        drawn,
        rect(0.0, 0.0, 300.0, 150.0),
        "contain 4:2 in 300x150"
    );
    texture.release();
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn fill_parent_cover_in_a_square_parent_crops_the_sides() -> Result<(), String> {
    let img = Md3Image::new(ImageSource::rgba(4, 2, vec![255u8; 32]))
        .fill_parent()
        .with_fit(Fit::Cover);
    let mut root: Box<dyn Widget> =
        Box::new(FlexContainer::new(fixed(300.0, 300.0)).with_child(img));
    let f = mount(&mut root);
    let (drawn, shape) = first_texture(&f.scene)?;
    assert_eq!(shape, rect(0.0, 0.0, 300.0, 300.0));
    assert_eq!(drawn, rect(-150.0, 0.0, 600.0, 300.0));
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn set_fit_and_set_alignment_after_mount_change_the_emitted_rect() -> Result<(), String> {
    let img = Md3Image::new(ImageSource::rgba(200, 100, vec![255u8; 80_000]))
        .with_size(100.0, 100.0)
        .with_fit(Fit::Cover);
    let mut root: Box<dyn Widget> = Box::new(img);
    let mut f = mount(&mut root);
    let (cover, _) = first_texture(&f.scene)?;
    assert_eq!(cover, rect(-50.0, 0.0, 200.0, 100.0), "cover, centered");

    let Some(img) = root.downcast_mut::<Md3Image>() else {
        return Err("root is not an Md3Image".into());
    };
    img.set_fit(Fit::Contain);
    f.draw(&mut root);
    let (contain, _) = first_texture(&f.scene)?;
    assert_eq!(contain, rect(0.0, 25.0, 100.0, 50.0));

    let Some(img) = root.downcast_mut::<Md3Image>() else {
        return Err("root is not an Md3Image".into());
    };
    img.set_alignment(ImageAlignment::TOP_LEFT);
    img.set_fit(Fit::Cover);
    f.draw(&mut root);
    let (aligned, _) = first_texture(&f.scene)?;
    assert_eq!(aligned, rect(0.0, 0.0, 200.0, 100.0), "cover, top left");
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn set_fit_with_the_same_value_changes_nothing() -> Result<(), String> {
    let img = Md3Image::new(ImageSource::rgba(200, 100, vec![255u8; 80_000]))
        .with_size(100.0, 100.0)
        .with_fit(Fit::Contain);
    let mut root: Box<dyn Widget> = Box::new(img);
    let mut f = mount(&mut root);
    let (before, _) = first_texture(&f.scene)?;
    let Some(img) = root.downcast_mut::<Md3Image>() else {
        return Err("root is not an Md3Image".into());
    };
    img.set_fit(Fit::Contain);
    assert_eq!(img.fit(), Fit::Contain);
    f.draw(&mut root);
    let (after, _) = first_texture(&f.scene)?;
    assert_eq!(before, after);
    Ok(())
}
