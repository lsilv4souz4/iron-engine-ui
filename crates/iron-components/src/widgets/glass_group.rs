//! Pieces of glass that flow into each other.
//!
//! [`Md3GlassGroup`] draws one piece of glass behind each of its items. Items
//! closer than the reach share one outline, with a rounded neck between them.
//! When the layout moves an item, its glass glides there on a spring; a new
//! item buds off the nearest one, and one that leaves is absorbed by it. The
//! whole group reads the backdrop once, whatever the number of items.
use iron_engine_core::layout::engine::LayoutBoxes;
use std::sync::Arc;

use crate::prelude::*;
use iron_engine_core::core::animation::SpringTrack;
use iron_engine_core::core::dirty::Dirty;
use iron_engine_core::scene::material::{MaterialShape, MaterialUnion, MAX_UNION_SHAPES};
use iron_engine_core::scene::paint::PaintCommand;
use md3_design::motion::SpringPreset;
use md3_design::MotionTokens;

use super::material_surface::Md3Material;

/// Distance in dp at which two items of a group start to join, by default.
pub const GLASS_GROUP_REACH: f32 = 12.0;

/// The glass of one item: its rectangle in the group, on springs.
#[derive(Debug)]
struct Piece {
    item: WidgetId,
    sides: [SpringTrack; 4],
    /// Its item is gone; it goes away when it arrives at its neighbor.
    leaving: bool,
}

impl Piece {
    fn new(item: WidgetId, rect: LayoutRect, motion: &MotionTokens) -> Self {
        let side = |v| SpringTrack::new(v, SpringPreset::DefaultSpatial).with_motion(motion);
        Self {
            item,
            sides: rect.to_array().map(side),
            leaving: false,
        }
    }
    fn rect(&self) -> LayoutRect {
        let [x, y, w, h] = self.sides.each_ref().map(SpringTrack::value);
        LayoutRect::new(x, y, w.max(0.0), h.max(0.0))
    }
    fn go_to(&mut self, rect: LayoutRect, now: bool) {
        for (side, target) in self.sides.iter_mut().zip(rect.to_array()) {
            if now {
                side.snap_to(target);
            } else {
                side.set_target(target);
            }
        }
    }
    fn moving(&self) -> bool {
        self.sides.iter().any(SpringTrack::is_active)
    }
}

/// An item of the group. One added to a group already on screen fades in while
/// its glass comes out of the neighbor.
#[derive(Debug)]
struct Item {
    inner: Box<dyn Widget>,
    shown: SpringTrack,
}

impl Item {
    #[cfg_attr(feature = "inspector", track_caller)]
    fn new(inner: Box<dyn Widget>, fades_in: bool) -> Self {
        let mut shown = SpringTrack::new(f32::from(!fades_in), SpringPreset::DefaultEffects);
        shown.set_target(1.0);
        Self { inner, shown }
    }
}

impl Widget for Item {
    iron_engine_core::delegate_widget! {
        inner;
        fn retained_layout(&self) -> bool {
            self.inner.retained_layout()
        }
        fn layout_clean(&self) -> bool {
            self.inner.layout_clean()
        }
        fn layout(
            &mut self,
            engine: &mut iron_engine_core::layout::LayoutEngine,
            ctx: &CssContext,
        ) -> iron_engine_core::layout::NodeId {
            self.shown.set_motion(&ctx.motion);
            self.inner.laid_out(engine, ctx)
        }
        fn paint_opacity(&self) -> f32 {
            self.inner.paint_opacity() * self.shown.value().clamp(0.0, 1.0)
        }
        fn set_reduced_motion(&mut self, reduced: bool) {
            if reduced {
                self.shown.snap_to(1.0);
            }
            self.inner.set_reduced_motion(reduced);
        }
        fn tick_idle(&self) -> bool {
            !self.shown.is_active() && self.inner.tick_idle()
        }
        fn tick(&mut self, dt: f32) -> bool {
            let inner = iron_engine_core::core::widget::tick_child(self.inner.as_mut(), dt);
            let fading = self.shown.is_active();
            self.shown.tick(dt);
            inner || fading
        }
    }
}

/// The rectangle of `others` closest to `rect`, shrunk around its middle: the
/// place where a piece appears or is absorbed.
fn nearest(rect: LayoutRect, others: &[LayoutRect]) -> Option<LayoutRect> {
    let middle = |r: &LayoutRect| [r.x + r.width * 0.5, r.y + r.height * 0.5];
    let [x, y] = middle(&rect);
    let distance = |r: &LayoutRect| {
        let [cx, cy] = middle(r);
        (cx - x).hypot(cy - y)
    };
    let host = others
        .iter()
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))?;
    let [cx, cy] = middle(host);
    let side = host.width.min(host.height) * 0.5;
    Some(LayoutRect::new(
        cx - side * 0.5,
        cy - side * 0.5,
        side,
        side,
    ))
}

/// Row (or column) of items over glass that joins when they are close and
/// parts when they move away.
///
/// For floating controls: a toolbar whose actions come out of one button, a
/// search field that splits from its bar. Up to [`MAX_UNION_SHAPES`] items
/// have glass. Reduced transparency and high contrast make it opaque, and
/// reduced motion places every piece at once.
#[derive(Debug)]
pub struct Md3GlassGroup {
    surface: Md3Material,
    reach: f32,
    radius: Option<f32>,
    pieces: Vec<Piece>,
    motion: MotionTokens,
    reduced_motion: bool,
    placed: bool,
}

impl Md3GlassGroup {
    /// An empty row of items over the glass of `variant`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(variant: GlassVariant) -> Self {
        let mut surface = Md3Material::glass(variant, FlexContainer::row());
        surface.container = FlexContainer::row();
        surface.container.style = FlexDivStyle::row().with_gap(8.0);
        Self {
            surface,
            reach: GLASS_GROUP_REACH,
            radius: None,
            pieces: Vec::new(),
            motion: MotionTokens::default(),
            reduced_motion: false,
            placed: false,
        }
    }

    /// Adds an item, with a piece of glass of its size behind it. An item
    /// without area (hidden, or animated down to nothing) has no glass.
    pub fn with_item(mut self, item: impl Widget + 'static) -> Self {
        self.add_item(item);
        self
    }

    /// Adds an item at the end. In a group already on screen its glass comes
    /// out of the nearest one.
    pub fn add_item(&mut self, item: impl Widget + 'static) {
        let item = Item::new(Box::new(item), self.placed && !self.reduced_motion);
        self.surface.container.add_child(item);
    }

    /// Keeps the first `len` items. The glass of the others goes into the
    /// nearest one that stays.
    pub fn truncate_items(&mut self, len: usize) {
        if len < self.surface.container.children.len() {
            self.surface.container.children.truncate(len);
            self.surface
                .container
                .mark_dirty(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Number of items.
    pub fn item_count(&self) -> usize {
        self.surface.container.children.len()
    }

    /// Layout of the items: direction, gap, padding. The gap against the
    /// reach decides which items are joined at rest.
    pub fn with_layout_style(mut self, style: FlexDivStyle) -> Self {
        self.surface.container.style = style;
        self
    }

    /// Distance in dp at which two items start to join. Zero keeps them
    /// apart until they touch.
    pub fn with_reach(mut self, dp: f32) -> Self {
        self.reach = if dp.is_finite() { dp.max(0.0) } else { 0.0 };
        self
    }

    /// Corner radius of the pieces, in dp. Without it each one is a capsule.
    pub fn with_corner_radius(mut self, dp: f32) -> Self {
        self.radius = dp.is_finite().then_some(dp.max(0.0));
        self
    }

    /// Tunes the glass over the theme's, as [`Md3Material::with_glass_tuning`].
    pub fn with_glass_tuning(
        mut self,
        tuning: iron_engine_core::scene::material::GlassTuning,
    ) -> Self {
        self.surface = self.surface.with_glass_tuning(tuning);
        self
    }

    /// The glass lights up where it is pressed, as [`Md3Material::with_interactive`].
    pub fn with_interactive(mut self, interactive: bool) -> Self {
        self.surface = self.surface.with_interactive(interactive);
        self
    }

    /// `true` while a piece is on its way to its item.
    pub fn is_moving(&self) -> bool {
        self.pieces.iter().any(|p| p.leaving || p.moving())
    }

    /// The outline of the glass with the group at `origin`.
    fn union(&self, origin: LayoutRect) -> Option<MaterialUnion> {
        let shapes = self.pieces.iter().map(|piece| {
            let r = piece.rect();
            MaterialShape {
                rect: LayoutRect::new(origin.x + r.x, origin.y + r.y, r.width, r.height),
                radius: self.radius.unwrap_or(r.width.min(r.height) * 0.5),
            }
        });
        MaterialUnion::new(shapes, self.reach)
    }

    /// Sends each piece to where the layout put its item.
    fn place(&mut self, boxes: &LayoutBoxes) {
        let Some(own) = boxes.get(&self.surface.id()).copied() else {
            return;
        };
        let items: Vec<(WidgetId, LayoutRect)> = self
            .surface
            .children()
            .iter()
            .filter_map(|c| {
                let r = boxes.get(&c.id())?;
                let local = LayoutRect::new(r.x - own.x, r.y - own.y, r.width, r.height);
                (r.width > 0.5 && r.height > 0.5).then_some((c.id(), local))
            })
            .take(MAX_UNION_SHAPES)
            .collect();
        let now = self.reduced_motion || !self.placed;
        let drawn: Vec<LayoutRect> = self.pieces.iter().map(Piece::rect).collect();
        for &(id, rect) in &items {
            if let Some(piece) = self.pieces.iter_mut().find(|p| p.item == id) {
                piece.leaving = false;
                piece.go_to(rect, now);
                continue;
            }
            let start = if now { None } else { nearest(rect, &drawn) };
            let mut piece = Piece::new(id, start.unwrap_or(rect), &self.motion);
            piece.go_to(rect, false);
            self.pieces.push(piece);
        }
        let stay: Vec<LayoutRect> = items.iter().map(|(_, r)| *r).collect();
        self.pieces.retain_mut(|piece| {
            if items.iter().any(|(id, _)| *id == piece.item) {
                return true;
            }
            match nearest(piece.rect(), &stay) {
                Some(host) if !now => {
                    piece.leaving = true;
                    piece.go_to(host, false);
                    true
                }
                _ => false,
            }
        });
        self.placed |= !items.is_empty();
        if self.is_moving() {
            self.surface.mark_paint();
        }
    }
}

impl Widget for Md3GlassGroup {
    iron_engine_core::delegate_widget! {
        surface;
        fn requires_ordered_paint(&self) -> bool {
            true
        }
        fn layout(
            &mut self,
            engine: &mut iron_engine_core::layout::LayoutEngine,
            ctx: &CssContext,
        ) -> iron_engine_core::layout::NodeId {
            if self.motion != ctx.motion {
                self.motion = ctx.motion;
                for side in self.pieces.iter_mut().flat_map(|p| &mut p.sides) {
                    side.set_motion(&ctx.motion);
                }
            }
            self.surface.laid_out(engine, ctx)
        }
        fn retained_layout(&self) -> bool {
            self.surface.retained_layout()
        }
        fn layout_clean(&self) -> bool {
            self.surface.layout_clean()
        }
        fn update_layout_boxes(
            &mut self,
            boxes: &LayoutBoxes,
        ) {
            self.surface.update_layout_boxes(boxes);
            self.place(boxes);
        }
        fn set_reduced_motion(&mut self, reduced: bool) {
            self.reduced_motion = reduced;
            self.surface.set_reduced_motion(reduced);
        }
        fn tick_idle(&self) -> bool {
            !self.is_moving() && self.surface.tick_idle()
        }
        fn tick(&mut self, dt: f32) -> bool {
            let inner = iron_engine_core::core::widget::tick_child(&mut self.surface, dt);
            if !self.is_moving() {
                return inner;
            }
            for side in self.pieces.iter_mut().flat_map(|p| &mut p.sides) {
                side.tick(dt);
            }
            self.pieces.retain(|p| !p.leaving || p.moving());
            if let Some(flags) = self.surface.dirty_flags() {
                flags.mark(Dirty::PAINT);
            }
            true
        }
        fn render(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            theme: &ThemeManager,
            out: &mut Vec<GpuPrimitiveInstance>,
        ) {
            // Opaque pieces, for hosts with the flat output only.
            self.surface.painted.set(rect);
            let mut style = self.surface.resolved_style(theme);
            for shape in self.union(rect).iter().flat_map(MaterialUnion::shapes) {
                style.corner_radius = shape.radius;
                out.push(style.fallback_instance(shape.rect, clip));
            }
        }
        fn ordered_paint(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            theme: &ThemeManager,
            _primitives: &[GpuPrimitiveInstance],
            _text: &[TextDrawCommand],
            overlay: bool,
            out: &mut Vec<PaintCommand>,
        ) {
            let Some(union) = self.union(rect).filter(|_| !overlay) else {
                return;
            };
            self.surface.painted.set(rect);
            let bounds = union.bounds();
            if bounds.intersect(clip).is_empty() {
                return;
            }
            let mut style = self.surface.resolved_style(theme);
            style.corner_radius = union.corner_radius();
            style.geometry = md3_design::shape::CornerGeometry::Circular;
            // The press is kept from the group's corner, the glow from the
            // glass's.
            style.glass.glow_center[0] += rect.x - bounds.x;
            style.glass.glow_center[1] += rect.y - bounds.y;
            out.push(PaintCommand::Material {
                rect: bounds,
                clip,
                style,
                union: Some(Arc::new(union)),
            });
        }
    }
}
