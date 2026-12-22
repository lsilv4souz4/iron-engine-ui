//! "Instancing" section of the 3D scene page.
//!
//! A field of 20 x 20 columns, a single mesh drawn 400 times in one draw
//! call, under the gradient sky (`Environment`). The height of each column
//! comes from a fixed wave; clicking a column shows which copy it was.

use crate::i18n::{is_pt, tr};
use crate::presentation::Label;
use iron_engine_ui::core::widget::FlexContainer;
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::scene3d::{
    host_gpu, Camera, Environment, Light, LinearRgba, Material, Md3Scene3D, Mesh, Node, PickKind,
    Quat, Scene, SceneHandle, Transform, Vec3,
};
use iron_engine_ui::widgets::Md3Text;

const W: f32 = 328.0;
const H: f32 = 220.0;
/// Columns per side.
pub const SIDE: usize = 20;

/// The field of columns and the camera.
pub fn field() -> (Scene, Camera) {
    let mut scene = Scene::new();
    let column = scene.add_mesh(Mesh::cuboid(Vec3::new(0.16, 1.0, 0.16)));
    let teal = scene.add_material(
        Material::color(LinearRgba::hex(0x2A9D8F))
            .with_metallic(0.2)
            .with_roughness(0.35),
    );
    let mut instances = Vec::with_capacity(SIDE * SIDE);
    for z in 0..SIDE {
        for x in 0..SIDE {
            let (fx, fz) = (x as f32 - 9.5, z as f32 - 9.5);
            let h = 0.25 + 0.9 * (0.5 + 0.5 * (fx * 0.45).sin() * (fz * 0.35).cos());
            instances.push(
                Transform::from_translation(Vec3::new(fx * 0.22, h * 0.5, fz * 0.22))
                    .with_scale(Vec3::new(1.0, h, 1.0)),
            );
        }
    }
    scene.add(
        Node::new("columns")
            .with_mesh(column, teal)
            .with_instances(instances),
    );
    let sun = Quat::from_axis_angle(Vec3::Y, -0.5) * Quat::from_axis_angle(Vec3::X, -0.9);
    scene.add(
        Node::new("sun")
            .with_transform(Transform::IDENTITY.with_rotation(sun))
            .with_light(Light::directional(2.0).with_shadows(true)),
    );
    scene.set_environment(Some(Environment::studio()));
    scene.set_ambient([0.0; 3]);
    let camera = Camera::perspective(Vec3::new(3.4, 3.0, 4.2), Vec3::new(0.0, 0.3, 0.0), 40.0);
    (scene, camera)
}

/// The section: title, clicked column and the view.
pub fn section() -> FlexContainer {
    let mut col = FlexContainer::col();
    col.style.gap_row = CssValue::Dp(8.0);
    col.add_child(Label::new(tr(
        "Instancing: 400 columns of a single mesh, in one draw, under a gradient sky",
    )));
    let picked = Signal::new(String::from(tr("Click a column.")));
    col.add_child(Md3Text::new(picked));
    let (scene, camera) = field();
    col.add_child(crate::demos::common::wide(
        Md3Scene3D::new(SceneHandle::new(scene), camera, host_gpu())
            .with_on_pick(move |ev| {
                if ev.kind == PickKind::Click {
                    if let Some(i) = ev.instance {
                        let (row, column, total) = (i / SIDE + 1, i % SIDE + 1, SIDE * SIDE);
                        picked.set(if is_pt() {
                            format!(
                                "Coluna clicada: linha {row}, coluna {column} (cópia {i} de {total})."
                            )
                        } else {
                            format!(
                                "Clicked column: row {row}, column {column} (copy {i} of {total})."
                            )
                        });
                    }
                }
            })
            .with_size(W, H)
            .with_label(tr("Field of 400 teal columns with wave-shaped heights"))
            .with_hint(tr(
                "Arrows rotate, + and - zoom, Home frames the scene, Enter picks the middle column",
            )),
    ).with_label(tr("Field of 400 teal columns with wave-shaped heights")));
    col
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_ui::scene3d::Ray;

    #[test]
    fn four_hundred_instances_and_a_clickable_one() -> Result<(), String> {
        let (scene, _) = field();
        let node = scene.find_by_name("columns").ok_or("node")?;
        let n = scene.node(node).and_then(|n| n.instances()).map(<[_]>::len);
        assert_eq!(n, Some(SIDE * SIDE));
        // Straight down onto the first column (x = z = -9.5 * 0.22).
        let p = -9.5 * 0.22;
        let ray = Ray::new(Vec3::new(p, 5.0, p), -Vec3::Y).ok_or("ray")?;
        let hit = scene.raycast(&ray).ok_or("hit")?;
        assert_eq!(hit.instance, Some(0));
        Ok(())
    }
}
