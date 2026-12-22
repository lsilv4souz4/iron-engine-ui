//! "PBR showroom" section of the 3D scene page.
//!
//! Two rows of spheres, plastic on top and metal below, with roughness rising
//! from left to right, on a floor. The view is an `Md3Scene3D`: drag rotates,
//! Shift+drag or the middle button pans, the wheel or a pinch zooms, and the
//! keyboard works too. It only draws on the GPU when the camera or the scene
//! changes; at rest it costs nothing.

use crate::i18n::tr;
use crate::presentation::Label;
use iron_engine_ui::core::widget::FlexContainer;
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::scene3d::{
    host_gpu, Camera, Environment, Light, LinearRgba, Material, Md3Scene3D, Mesh, Node, Quat,
    Scene, SceneHandle, Transform, Vec3,
};

const W: f32 = 328.0;
const H: f32 = 220.0;

/// The material showroom and its camera.
pub fn showroom() -> (Scene, Camera) {
    let mut scene = Scene::new();
    let ball = scene.add_mesh(Mesh::sphere(0.38, 48, 24));
    let floor = scene.add_mesh(Mesh::plane(8.0));
    let floor_mat =
        scene.add_material(Material::color(LinearRgba::hex(0xD8D4CC)).with_roughness(0.9));
    scene.add(
        Node::new("floor")
            .with_mesh(floor, floor_mat)
            .with_translation(Vec3::new(0.0, -0.95, 0.0)),
    );
    for i in 0..5 {
        let rough = 0.05 + i as f32 * 0.235;
        let x = -1.8 + i as f32 * 0.9;
        let plastic =
            scene.add_material(Material::color(LinearRgba::hex(0x1E6FD9)).with_roughness(rough));
        let metal = scene.add_material(Material::metal(LinearRgba::hex(0xE6B34A), rough));
        scene.add(
            Node::new(format!("plastic {i}"))
                .with_mesh(ball, plastic)
                .with_translation(Vec3::new(x, 0.45, 0.0)),
        );
        scene.add(
            Node::new(format!("metal {i}"))
                .with_mesh(ball, metal)
                .with_translation(Vec3::new(x, -0.45, 0.0)),
        );
    }
    let sun = Quat::from_axis_angle(Vec3::Y, 0.5) * Quat::from_axis_angle(Vec3::X, -0.6);
    scene.add(
        Node::new("sun")
            .with_transform(Transform::IDENTITY.with_rotation(sun))
            .with_light(Light::directional(2.5).with_shadows(true)),
    );
    scene.add(
        Node::new("lamp")
            .with_translation(Vec3::new(-1.5, 1.2, 1.6))
            .with_light(Light::point(6.0).with_color([1.0, 0.8, 0.6])),
    );
    // The sky lights the scene, so smooth metal mirrors something.
    scene.set_environment(Some(Environment::studio()));
    scene.set_ambient([0.0; 3]);
    let camera = Camera::perspective(Vec3::new(0.0, 0.25, 4.6), Vec3::new(0.0, -0.05, 0.0), 40.0);
    (scene, camera)
}

/// The section: title, instructions and the 3D view.
pub fn section() -> FlexContainer {
    let mut col = FlexContainer::col();
    col.style.gap_row = CssValue::Dp(8.0);
    col.add_child(Label::new(tr(
        "PBR showroom on the GPU: plastic on top, metal below, roughness from 0 to 1",
    )));
    col.add_child(Label::new(tr(
        "Drag to rotate; Shift+drag pans; the wheel zooms; Home frames everything.",
    )));
    let (scene, camera) = showroom();
    col.add_child(
        crate::demos::common::wide(
            Md3Scene3D::new(SceneHandle::new(scene), camera, host_gpu())
                .with_size(W, H)
                .with_label(tr(
                    "3D material showroom: blue plastic and golden metal spheres",
                ))
                .with_hint(tr("Arrows rotate, + and - zoom, Home frames the scene")),
        )
        .with_label(tr(
            "3D material showroom: blue plastic and golden metal spheres",
        )),
    );
    col
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn showroom_has_ten_balls_a_floor_and_two_lights() {
        let (scene, _) = showroom();
        let mut meshes = 0;
        let mut lights = 0;
        scene.visit(|_, n, _| {
            meshes += usize::from(n.mesh().is_some());
            lights += usize::from(n.light().is_some());
        });
        assert_eq!((meshes, lights), (11, 2));
    }

    #[test]
    fn the_middle_of_the_view_sees_a_ball() {
        let (scene, camera) = showroom();
        let ray = camera.ray_from_pixel(W / 2.0, H * 0.3, W, H);
        let hit = ray.and_then(|r| scene.raycast(&r));
        let name = hit
            .and_then(|h| scene.node(h.node))
            .map(|n| n.name().to_owned());
        assert_eq!(name.as_deref(), Some("plastic 2"));
    }
}
