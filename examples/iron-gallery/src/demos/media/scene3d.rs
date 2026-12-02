//! 3D scene page (`iron-scene3d`). Only composes public APIs.
//!
//! PBR materials drawn on the GPU (section in `scene3d_pbr`).
//!
//! The math and the scene graph, without a GPU. The scene (a base, a cube, a
//! rotated child cube on top and a tower) is projected by the camera and
//! drawn as a wireframe on a `Canvas2D`; the ray of the center pixel says
//! which object a click there would hit. The page does not animate: once
//! mounted, it rests.

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::demos::media::canvas::canvas_image;
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::presentation::Label;
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::render::{Canvas2D, CanvasColor, Path2D, StrokeStyle};
use iron_scene3d::{Aabb, Camera, Mat4, Node, Quat, Scene, Transform, Vec3};

const W: f32 = 328.0;
const H: f32 = 240.0;

pub const PAGE: Page = Page::new(
    "scene3d",
    build_scene3d_demo,
    GallerySection::Components,
    "Charts and drawing",
    "3D scene",
    "3D scene (iron-scene3d) with parent and child nodes, perspective camera, click ray and PBR material.",
    "let mut scene = Scene::new();\nlet cube = scene.add(Node::new(\"cube\").with_bounds(Aabb::from_center_half(Vec3::ZERO, Vec3::splat(0.5))));\nscene.add_child(cube, Node::new(\"top\").with_translation(Vec3::new(0.0, 1.0, 0.0)));\nlet camera = Camera::perspective(Vec3::new(3.0, 2.5, 4.0), Vec3::ZERO, 45.0);\nlet ray = camera.ray_from_pixel(164.0, 120.0, 328.0, 240.0).unwrap();\nlet hit = scene.raycast(&ray); // Some(RaycastHit { node: cube, .. })",
);

/// The sample scene and its camera.
fn demo_scene() -> (Scene, Camera) {
    let mut scene = Scene::new();
    scene.add(
        Node::new("base")
            .with_bounds(Aabb::from_center_half(
                Vec3::ZERO,
                Vec3::new(2.0, 0.05, 2.0),
            ))
            .with_translation(Vec3::new(0.0, -0.55, 0.0)),
    );
    let cube = scene.add(
        Node::new(tr("cube"))
            .with_bounds(Aabb::from_center_half(Vec3::ZERO, Vec3::splat(0.5)))
            .with_transform(Transform::IDENTITY.with_rotation(Quat::from_axis_angle(Vec3::Y, 0.4))),
    );
    scene.add_child(
        cube,
        Node::new(tr("child cube"))
            .with_bounds(Aabb::from_center_half(Vec3::ZERO, Vec3::splat(0.25)))
            .with_transform(
                Transform::from_translation(Vec3::new(0.0, 0.75, 0.0))
                    .with_rotation(Quat::from_axis_angle(Vec3::Y, 0.8)),
            ),
    );
    scene.add(
        Node::new(tr("tower"))
            .with_bounds(Aabb::from_center_half(Vec3::ZERO, Vec3::new(0.2, 0.8, 0.2)))
            .with_translation(Vec3::new(-1.3, 0.25, -0.9)),
    );
    let camera = Camera::perspective(Vec3::new(4.2, 3.4, 5.4), Vec3::new(0.0, -0.1, 0.0), 45.0);
    (scene, camera)
}

/// Pairs of `Aabb::corners` corners that form the 12 edges.
const EDGES: [(usize, usize); 12] = [
    (0, 1),
    (2, 3),
    (4, 5),
    (6, 7),
    (0, 2),
    (1, 3),
    (4, 6),
    (5, 7),
    (0, 4),
    (1, 5),
    (2, 6),
    (3, 7),
];

/// World point to logical canvas pixel (`None` behind the camera).
fn project(view_projection: &Mat4, p: Vec3) -> Option<(f32, f32)> {
    let clip = view_projection.mul_vec4(p.extend(1.0));
    if clip.w <= f32::EPSILON {
        return None;
    }
    let (x, y) = (clip.x / clip.w, clip.y / clip.w);
    Some(((x * 0.5 + 0.5) * W, (0.5 - y * 0.5) * H))
}

fn wireframe(c: &mut Canvas2D, scene: &Scene, camera: &Camera) {
    let vp = camera.view_projection(W / H);
    let palette = [
        CanvasColor::rgba(120, 120, 120, 255),
        CanvasColor::rgba(30, 110, 200, 255),
        CanvasColor::rgba(200, 90, 30, 255),
        CanvasColor::rgba(30, 140, 90, 255),
    ];
    let mut index = 0usize;
    c.set_stroke_style(StrokeStyle::new(1.5));
    scene.visit_visible(|_, node, world| {
        let Some(bounds) = node.bounds() else {
            return;
        };
        let corners = bounds
            .corners()
            .map(|p| project(&vp, world.transform_point3(p)));
        let mut path = Path2D::new();
        for (a, b) in EDGES {
            if let (Some(Some(pa)), Some(Some(pb))) = (corners.get(a), corners.get(b)) {
                path.move_to(pa.0, pa.1).line_to(pb.0, pb.1);
            }
        }
        if let Some(color) = palette.get(index % palette.len()) {
            c.set_stroke(*color);
        }
        c.stroke(&path);
        index += 1;
    });
    // Crosshair at the center pixel (where the ray of the caption passes).
    c.set_stroke(CanvasColor::rgba(20, 20, 20, 255));
    let mut cross = Path2D::new();
    cross
        .move_to(W / 2.0 - 6.0, H / 2.0)
        .line_to(W / 2.0 + 6.0, H / 2.0)
        .move_to(W / 2.0, H / 2.0 - 6.0)
        .line_to(W / 2.0, H / 2.0 + 6.0);
    c.stroke(&cross);
}

/// What the ray of the center pixel hits, as text.
fn center_hit(scene: &Scene, camera: &Camera) -> String {
    let hit = camera
        .ray_from_pixel(W / 2.0, H / 2.0, W, H)
        .and_then(|ray| scene.raycast(&ray));
    match hit.and_then(|h| {
        scene
            .node(h.node)
            .map(|n| (n.name().to_owned(), h.distance))
    }) {
        Some((name, distance)) => {
            if is_pt() {
                format!("Um clique na mira acerta \"{name}\", a {distance:.2} unidades da câmera.")
            } else {
                format!("A click on the crosshair hits \"{name}\", {distance:.2} units from the camera.")
            }
        }
        None => tr("A click on the crosshair hits nothing.").to_owned(),
    }
}

/// The full page.
pub fn build_scene3d_demo() -> Box<dyn Widget> {
    let mut col = page();
    col.add_child(crate::demos::media::scene3d_gltf::section());
    col.add_child(crate::demos::media::scene3d_anim::section());
    col.add_child(crate::demos::media::scene3d_pbr::section());
    col.add_child(crate::demos::media::scene3d_instances::section());
    col.add_child(crate::demos::media::scene3d_jpeg::section());
    let (scene, camera) = demo_scene();
    let mut section = FlexContainer::col();
    section.style.gap_row = CssValue::Dp(8.0);
    section.add_child(Label::new(tr(
        "Scene graph projected by the camera (wireframe on Canvas2D)",
    )));
    section.add_child(Label::new(center_hit(&scene, &camera)));
    section.add_child(Label::new(if is_pt() {
        format!(
            "{} nós na cena; o cubo filho herda a rotação do cubo.",
            scene.len()
        )
    } else {
        format!(
            "{} nodes in the scene; the child cube inherits the rotation of the cube.",
            scene.len()
        )
    }));
    section.add_child(canvas_image(
        W,
        H,
        tr("3D scene as a wireframe"),
        move |c| {
            wireframe(c, &scene, &camera);
        },
    ));
    col.add_child(section);
    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn center_ray_hits_the_cube() {
        let (scene, camera) = demo_scene();
        assert!(center_hit(&scene, &camera).contains("\"cube\""));
    }

    #[test]
    fn every_corner_projects_inside_the_canvas() {
        let (scene, camera) = demo_scene();
        let vp = camera.view_projection(W / H);
        scene.visit_visible(|_, node, world| {
            if let Some(b) = node.bounds() {
                for p in b.corners() {
                    let projected = project(&vp, world.transform_point3(p));
                    assert!(projected.is_some(), "corner behind the camera");
                    let (x, y) = projected.unwrap_or((-1.0, -1.0));
                    assert!((0.0..=W).contains(&x) && (0.0..=H).contains(&y), "{x},{y}");
                }
            }
        });
    }
}
