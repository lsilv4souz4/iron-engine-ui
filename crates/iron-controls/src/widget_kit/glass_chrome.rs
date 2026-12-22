//! Glass on the navigation layer.
//!
//! When the app style gives a component's slot the glass material, bars,
//! sheets, menus and floating buttons swap their opaque container for the regular glass material. The
//! component paints as usual; its ordered paint calls [`paint_glass_chrome`]
//! with the indices of its container primitives. Off (the default), nothing
//! changes: the component keeps the default ordered paint.

use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::TextDrawCommand;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::scene::material::{GlassVariant, MaterialStyle};
use iron_engine_core::scene::paint::{append_paint, PaintCommand};
use iron_engine_core::scene::GroupEffects;
use md3_design::shape::CornerGeometry;

/// Ordered paint with each primitive at `containers` replaced by glass:
/// its shadow stays behind the glass, its state layer, ripple and border are
/// drawn over it, and every other primitive follows in order.
pub fn paint_glass_chrome(
    containers: &[usize],
    clip: LayoutRect,
    theme: &ThemeManager,
    primitives: &[GpuPrimitiveInstance],
    text: &[TextDrawCommand],
    out: &mut Vec<PaintCommand>,
) {
    let mut rest = Vec::with_capacity(primitives.len());
    for (i, p) in primitives.iter().enumerate() {
        if !containers.contains(&i) {
            rest.push(*p);
            continue;
        }
        // Glass casts its own shadow; the container's stays for a glass
        // tuned to cast none.
        let shadow = (p.shadow_data[3] > 0.0 || p.shadow_key[3] > 0.0)
            && MaterialStyle::glass(GlassVariant::Regular, theme)
                .glass
                .shadow
                .opacity
                <= 0.0;
        if shadow {
            let mut behind = *p;
            behind.bg_color = [0.0; 4];
            behind.state_color = [0.0; 4];
            behind.border_color = [0.0; 4];
            behind.ripple_data = [0.0; 4];
            behind.notch_data = [0.0; 4];
            append_paint(out, &[behind], &[]);
        }
        glass_for(p, clip, theme, out);
        let mut over = *p;
        over.bg_color = [0.0; 4];
        over.shadow_data = [0.0; 4];
        over.shadow_key = [0.0; 4];
        let visible = over.state_color[3] > 0.0
            || over.ripple_data[3] > 0.0
            || (over.border_color[3] > 0.0 && over.notch_data[2] > 0.0);
        if visible {
            rest.push(over);
        }
    }
    paint_ink(
        &rest,
        text,
        over_glass(containers, primitives).intersect(clip),
        theme,
        out,
    );
}

/// The labels and icons over the glass. Those in the inks of a surface
/// (`on_surface`, `on_surface_variant`) take their light from what is behind
/// them, as [`ColorRole::VibrantPrimary`](md3_design::ColorRole) does; the
/// others, over a container of their own, stay as they are.
fn paint_ink(
    primitives: &[GpuPrimitiveInstance],
    text: &[TextDrawCommand],
    clip: LayoutRect,
    theme: &ThemeManager,
    out: &mut Vec<PaintCommand>,
) {
    let scheme = theme.scheme();
    let inks = [scheme.on_surface, scheme.on_surface_variant].map(|c| c.to_linear_f32_rgba());
    let (vibrant, plain): (Vec<_>, Vec<_>) = text
        .iter()
        .cloned()
        .partition(|t| inks.iter().any(|ink| same_ink(*ink, t.color)));
    append_paint(out, primitives, &plain);
    let Some(effects) = GroupEffects::for_role(Some(md3_design::ColorRole::VibrantPrimary)) else {
        return append_paint(out, &[], &vibrant);
    };
    if !vibrant.is_empty() {
        let mut commands = Vec::new();
        append_paint(&mut commands, &[], &vibrant);
        out.push(PaintCommand::Effects {
            rect: clip,
            effects: effects.clone(),
            commands,
        });
    }
}

/// The box around the glass containers: what is worth reading back for the ink.
fn over_glass(containers: &[usize], primitives: &[GpuPrimitiveInstance]) -> LayoutRect {
    let edges = containers
        .iter()
        .filter_map(|i| primitives.get(*i))
        .map(|p| p.bounds)
        .fold(None::<[f32; 4]>, |all, [x, y, w, h]| {
            let [l, t, r, b] = all.unwrap_or([x, y, x + w, y + h]);
            Some([l.min(x), t.min(y), r.max(x + w), b.max(y + h)])
        });
    let [l, t, r, b] = edges.unwrap_or_default();
    LayoutRect::new(l, t, r - l, b - t)
}

/// The same color, at any opacity.
fn same_ink(ink: [f32; 4], color: [f32; 4]) -> bool {
    let [r, g, b, _] = ink;
    let [x, y, z, _] = color;
    (r - x).abs() + (g - y).abs() + (b - z).abs() < 1e-4
}

/// Where a menu painted its floating surfaces, so the ordered paint can turn
/// them into glass without guessing from colors: the menu painter notes the
/// index of each surface it emits, relative to where the widget's own
/// primitives start. Bookkeeping, not appearance: it compares equal and a
/// clone starts afresh.
#[derive(Debug, Default)]
pub struct SurfaceMarks {
    base: std::cell::Cell<usize>,
    at: std::cell::RefCell<Vec<usize>>,
}

impl Clone for SurfaceMarks {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PartialEq for SurfaceMarks {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for SurfaceMarks {}

impl SurfaceMarks {
    /// Starts a paint: the widget's primitives begin at `len` of the shared
    /// list, and the surfaces of the last paint are forgotten.
    pub fn begin(&self, len: usize) {
        self.base.set(len);
        self.at.borrow_mut().clear();
    }
    /// Notes that the next primitive pushed (at `len` of the shared list) is a
    /// floating surface.
    pub fn mark(&self, len: usize) {
        self.at.borrow_mut().push(len);
    }
    /// Takes over the surfaces another widget painted into the same list.
    pub fn absorb(&self, other: &SurfaceMarks) {
        let theirs = other.at.borrow();
        self.at.borrow_mut().extend(theirs.iter().copied());
    }
    /// Indices of the surfaces among the widget's own primitives.
    pub fn indices(&self) -> Vec<usize> {
        let base = self.base.get();
        self.at
            .borrow()
            .iter()
            .map(|i| i.saturating_sub(base))
            .collect()
    }
}

/// Ordered paint of a menu: with glass on, each primitive at `surfaces` (the
/// floating surfaces the menu painter marked) becomes glass. Static menus
/// are content, not marked, and stay opaque.
pub(crate) fn paint_menu_glass(
    glass: bool,
    surfaces: &SurfaceMarks,
    clip: LayoutRect,
    theme: &ThemeManager,
    primitives: &[GpuPrimitiveInstance],
    text: &[TextDrawCommand],
    out: &mut Vec<PaintCommand>,
) {
    let surfaces = if glass {
        surfaces.indices()
    } else {
        Vec::new()
    };
    if surfaces.is_empty() {
        append_paint(out, primitives, text);
    } else {
        paint_glass_chrome(&surfaces, clip, theme, primitives, text, out);
    }
}

/// Glass with the rect and corners of `container`. Material corners are
/// uniform: sides whose corners are square (a sheet at the bottom edge) are
/// pushed out by the radius and clipped back, so they stay square.
fn glass_for(
    container: &GpuPrimitiveInstance,
    clip: LayoutRect,
    theme: &ThemeManager,
    out: &mut Vec<PaintCommand>,
) {
    let [x, y, w, h] = container.bounds;
    let [tl, tr, br, bl] = container.corner_radii;
    let radius = tl.max(tr).max(br).max(bl).max(0.0);
    let square = |a: f32, b: f32| a <= 0.0 && b <= 0.0 && radius > 0.0;
    let grow = |hit: bool| if hit { radius } else { 0.0 };
    let (top, right, bottom, left) = (
        grow(square(tl, tr)),
        grow(square(tr, br)),
        grow(square(br, bl)),
        grow(square(bl, tl)),
    );
    let bounds = LayoutRect::new(x, y, w, h);
    let rect = LayoutRect::new(x - left, y - top, w + left + right, h + top + bottom);
    let mut style = MaterialStyle::glass(GlassVariant::Regular, theme);
    style.corner_radius = radius;
    style.geometry = CornerGeometry::Inherit;
    // The shadow falls outside the container, but never past a square side.
    let around = style.glass.shadow.outset();
    let room = |square: f32| if square > 0.0 { 0.0 } else { around };
    let painted = LayoutRect::new(
        bounds.x - room(left),
        bounds.y - room(top),
        bounds.width + room(left) + room(right),
        bounds.height + room(top) + room(bottom),
    );
    out.push(PaintCommand::Material {
        rect,
        clip: clip.intersect(painted),
        style,
        union: None,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn container(radii: [f32; 4]) -> GpuPrimitiveInstance {
        GpuPrimitiveInstance {
            bounds: [10.0, 20.0, 100.0, 50.0],
            corner_radii: radii,
            bg_color: [1.0; 4],
            ..Default::default()
        }
    }

    fn material(out: &[PaintCommand]) -> Option<(LayoutRect, LayoutRect, MaterialStyle)> {
        out.iter().find_map(|c| match c {
            PaintCommand::Material {
                rect, clip, style, ..
            } => Some((*rect, *clip, *style)),
            _ => None,
        })
    }

    #[test]
    fn the_container_becomes_glass_and_the_rest_follows() {
        let theme = ThemeManager::default();
        let label = GpuPrimitiveInstance {
            bounds: [20.0, 30.0, 10.0, 10.0],
            bg_color: [0.0, 0.0, 1.0, 1.0],
            ..Default::default()
        };
        let mut out = Vec::new();
        let all = LayoutRect::new(0.0, 0.0, 500.0, 500.0);
        paint_glass_chrome(
            &[0],
            all,
            &theme,
            &[container([16.0; 4]), label],
            &[],
            &mut out,
        );
        let (rect, _, style) = material(&out).unwrap_or_default_for_test();
        assert_eq!(rect, LayoutRect::new(10.0, 20.0, 100.0, 50.0));
        assert_eq!(style.corner_radius, 16.0);
        assert!(style.glass.is_active());
        // The opaque container is gone; the label stays, after the glass.
        let painted: Vec<_> = out
            .iter()
            .filter_map(|c| match c {
                PaintCommand::Paint { primitives, .. } => Some(primitives.clone()),
                _ => None,
            })
            .flatten()
            .collect();
        assert_eq!(painted, vec![label]);
    }

    #[test]
    fn surface_inks_are_vibrant_over_the_glass_and_the_others_are_not() {
        let theme = ThemeManager::default();
        let scheme = theme.scheme();
        let ink = |color: md3_design::color::Argb| TextDrawCommand {
            text: "Home".into(),
            x: 20.0,
            baseline_y: 40.0,
            size_pt: 14,
            color: color.to_linear_f32_rgba(),
            clip_bounds: [0.0, 0.0, 500.0, 500.0],
            icon_path: None,
            owned_icon_path: None,
            material_symbol: None,
            weight: 400,
            effects: Default::default(),
        };
        let text = [ink(scheme.on_surface), ink(scheme.on_primary_container)];
        let mut out = Vec::new();
        paint_glass_chrome(
            &[0],
            LayoutRect::new(0.0, 0.0, 500.0, 500.0),
            &theme,
            &[container([16.0; 4])],
            &text,
            &mut out,
        );
        let plain: usize = out
            .iter()
            .map(|c| match c {
                PaintCommand::Paint { text, .. } => text.len(),
                _ => 0,
            })
            .sum();
        assert_eq!(plain, 1, "only the ink with a container of its own");
        let group = out.iter().find_map(|c| match c {
            PaintCommand::Effects {
                rect,
                effects,
                commands,
            } => Some((*rect, effects.blend, commands.len())),
            _ => None,
        });
        let glass = LayoutRect::new(10.0, 20.0, 100.0, 50.0);
        assert_eq!(
            group,
            Some((glass, iron_engine_core::scene::BlendMode::Vibrant, 1)),
            "the group is as big as the glass, not as the window"
        );
    }

    #[test]
    fn square_sides_are_pushed_out_and_clipped_back() {
        let theme = ThemeManager::default();
        let mut out = Vec::new();
        let all = LayoutRect::new(0.0, 0.0, 500.0, 500.0);
        // Bottom sheet: round top, square bottom.
        paint_glass_chrome(
            &[0],
            all,
            &theme,
            &[container([28.0, 28.0, 0.0, 0.0])],
            &[],
            &mut out,
        );
        let (rect, clip, _) = material(&out).unwrap_or_default_for_test();
        assert_eq!(rect, LayoutRect::new(10.0, 20.0, 100.0, 78.0));
        // The shadow has room on every side but the square one.
        assert_eq!(clip, LayoutRect::new(0.0, 0.0, 140.0, 70.0));
    }

    #[test]
    fn shadow_goes_behind_and_the_state_layer_over_the_glass() {
        let mut theme = ThemeManager::default();
        let mut fab = container([16.0; 4]);
        fab.shadow_data = [0.0, 6.0, 0.0, 0.3];
        fab.state_color = [1.0, 1.0, 1.0, 0.08];
        let all = LayoutRect::new(0.0, 0.0, 500.0, 500.0);
        let kinds = |theme: &ThemeManager| -> Vec<_> {
            let mut out = Vec::new();
            paint_glass_chrome(&[0], all, theme, &[fab], &[], &mut out);
            out.iter()
                .map(|c| match c {
                    PaintCommand::Material { .. } => "vidro",
                    PaintCommand::Paint { primitives, .. }
                        if primitives.first().is_some_and(|p| p.shadow_data[3] > 0.0) =>
                    {
                        "sombra"
                    }
                    PaintCommand::Paint { .. } => "estado",
                    _ => "outro",
                })
                .collect()
        };
        // Glass casts its own shadow, and only one.
        assert_eq!(kinds(&theme), ["vidro", "estado"]);
        theme.set_glass_tuning(
            GlassVariant::Regular,
            md3_design::GlassTuning::NONE.with_shadow(0.0),
        );
        assert_eq!(kinds(&theme), ["sombra", "vidro", "estado"]);
    }

    trait OrDefault {
        fn unwrap_or_default_for_test(self) -> (LayoutRect, LayoutRect, MaterialStyle);
    }

    impl OrDefault for Option<(LayoutRect, LayoutRect, MaterialStyle)> {
        fn unwrap_or_default_for_test(self) -> (LayoutRect, LayoutRect, MaterialStyle) {
            self.unwrap_or((
                LayoutRect::default(),
                LayoutRect::default(),
                MaterialStyle::default(),
            ))
        }
    }
}
