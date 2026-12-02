//! E1: 3D math, scene graph, cameras and rays (pure CPU).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![allow(clippy::indexing_slicing)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_scene3d::{Aabb, Camera, Mat4, Node, Quat, Ray, Scene, Transform, Vec3};
use std::f32::consts::{FRAC_PI_2, PI};

const EPS: f32 = 1e-4;

#[test]
fn quat_rotates_x_to_minus_z_around_y() {
    // Right-hand rule: +90 degrees around +Y takes +X to -Z.
    let q = Quat::from_axis_angle(Vec3::Y, FRAC_PI_2);
    assert!(q.rotate(Vec3::X).abs_diff_eq(-Vec3::Z, EPS));
    // The matrix agrees with the quaternion.
    let m = Mat4::from_quat(q);
    assert!(m.transform_vector3(Vec3::X).abs_diff_eq(-Vec3::Z, EPS));
}

#[test]
fn quat_product_applies_right_side_first() {
    let a = Quat::from_axis_angle(Vec3::Z, FRAC_PI_2);
    let b = Quat::from_axis_angle(Vec3::Y, FRAC_PI_2);
    let v = Vec3::X;
    assert!((a * b).rotate(v).abs_diff_eq(a.rotate(b.rotate(v)), EPS));
}

#[test]
fn slerp_halfway_is_half_the_angle() {
    let a = Quat::IDENTITY;
    let b = Quat::from_axis_angle(Vec3::Y, PI / 2.0);
    let mid = a.slerp(b, 0.5);
    let expected = Quat::from_axis_angle(Vec3::Y, PI / 4.0);
    assert!(mid.dot(expected).abs() > 1.0 - EPS);
}

#[test]
fn trs_matches_product_of_parts() {
    let t = Vec3::new(1.0, 2.0, 3.0);
    let r = Quat::from_axis_angle(Vec3::new(1.0, 1.0, 0.0), 0.7);
    let s = Vec3::new(2.0, 0.5, 3.0);
    let a = Mat4::from_trs(t, r, s);
    let b = Mat4::from_translation(t) * Mat4::from_quat(r) * Mat4::from_scale(s);
    assert!(a.abs_diff_eq(&b, EPS));
}

#[test]
fn inverse_times_matrix_is_identity() {
    let m = Mat4::from_trs(
        Vec3::new(-4.0, 0.5, 9.0),
        Quat::from_yaw_pitch_roll(0.3, -1.1, 2.0),
        Vec3::new(1.5, 2.5, 0.25),
    ) * Mat4::perspective_rh(1.0, 1.6, 0.1, 100.0);
    let inv = m.inverse().unwrap();
    assert!((m * inv).abs_diff_eq(&Mat4::IDENTITY, 1e-3));
    assert!((inv * m).abs_diff_eq(&Mat4::IDENTITY, 1e-3));
    assert!(Mat4::from_scale(Vec3::new(1.0, 0.0, 1.0))
        .inverse()
        .is_none());
    let d = Mat4::from_scale(Vec3::new(2.0, 3.0, 4.0)).determinant();
    assert!((d - 24.0).abs() < EPS);
}

#[test]
fn perspective_maps_near_to_zero_and_far_to_one() {
    let p = Mat4::perspective_rh(1.0, 1.0, 0.5, 50.0);
    let near = p.transform_point3(Vec3::new(0.0, 0.0, -0.5));
    let far = p.transform_point3(Vec3::new(0.0, 0.0, -50.0));
    assert!(near.z.abs() < EPS, "near z = {}", near.z);
    assert!((far.z - 1.0).abs() < EPS, "far z = {}", far.z);
    let o = Mat4::orthographic_rh(-1.0, 1.0, -1.0, 1.0, 1.0, 11.0);
    assert!(o.transform_point3(Vec3::new(0.0, 0.0, -1.0)).z.abs() < EPS);
    assert!(
        (o.transform_point3(Vec3::new(1.0, 1.0, -11.0)) - Vec3::new(1.0, 1.0, 1.0)).length() < EPS
    );
}

#[test]
fn look_at_puts_target_on_minus_z() {
    let v = Mat4::look_at_rh(Vec3::new(3.0, 4.0, 5.0), Vec3::new(1.0, 1.0, 1.0), Vec3::Y).unwrap();
    let t = v.transform_point3(Vec3::new(1.0, 1.0, 1.0));
    assert!(t.x.abs() < EPS && t.y.abs() < EPS && t.z < 0.0);
    assert!(Mat4::look_at_rh(Vec3::ONE, Vec3::ONE, Vec3::Y).is_none());
}

#[test]
fn world_matrix_composes_parents() {
    let mut scene = Scene::new();
    let parent = scene.add(
        Node::new("arm").with_transform(
            Transform::from_translation(Vec3::new(10.0, 0.0, 0.0))
                .with_rotation(Quat::from_axis_angle(Vec3::Y, FRAC_PI_2)),
        ),
    );
    let child = scene
        .add_child(
            parent,
            Node::new("hand").with_translation(Vec3::new(1.0, 0.0, 0.0)),
        )
        .unwrap();
    let world = scene.world_matrix(child).unwrap();
    // +X of the child is rotated to -Z by the parent, then moved by +10 X.
    assert!(world
        .translation()
        .abs_diff_eq(Vec3::new(10.0, 0.0, -1.0), EPS));
    // `visit` sees the same matrix, parents first.
    let mut order = Vec::new();
    scene.visit(|id, _, w| {
        if id == child {
            assert!(w.abs_diff_eq(&world, EPS));
        }
        order.push(id);
    });
    assert_eq!(order, vec![parent, child]);
    assert_eq!(scene.find_by_name("hand"), Some(child));
}

#[test]
fn revision_moves_only_on_change() {
    let mut scene = Scene::new();
    let a = scene.add(Node::new("a"));
    let r0 = scene.revision();
    // Reading does not change anything.
    let _ = scene.world_matrix(a);
    let _ = scene.bounds();
    scene.visit(|_, _, _| {});
    assert_eq!(scene.revision(), r0);
    assert!(scene.set_transform(a, Transform::from_translation(Vec3::X)));
    assert!(scene.revision() > r0);
}

#[test]
fn removed_ids_stay_dead_after_slot_reuse() {
    let mut scene = Scene::new();
    let a = scene.add(Node::new("a"));
    let b = scene.add_child(a, Node::new("b")).unwrap();
    assert!(scene.remove(a));
    assert!(!scene.contains(a) && !scene.contains(b));
    assert_eq!(scene.len(), 0);
    let c = scene.add(Node::new("c"));
    assert!(scene.contains(c));
    assert!(!scene.contains(a) && !scene.contains(b));
    assert!(!scene.set_transform(a, Transform::IDENTITY));
    assert_eq!(scene.roots(), &[c]);
}

#[test]
fn set_parent_rejects_cycles() {
    let mut scene = Scene::new();
    let a = scene.add(Node::new("a"));
    let b = scene.add_child(a, Node::new("b")).unwrap();
    assert!(!scene.set_parent(a, Some(b)));
    assert!(!scene.set_parent(a, Some(a)));
    assert!(scene.set_parent(b, None));
    assert_eq!(scene.roots(), &[a, b]);
    assert!(scene.set_parent(a, Some(b)));
    assert_eq!(scene.roots(), &[b]);
    assert_eq!(scene.parent(a), Some(b));
}

#[test]
fn ray_hits_box_and_triangle() {
    let ray = Ray::new(Vec3::new(0.0, 0.0, 5.0), -Vec3::Z).unwrap();
    let unit = Aabb::from_center_half(Vec3::ZERO, Vec3::ONE);
    assert!((ray.intersect_aabb(&unit).unwrap() - 4.0).abs() < EPS);
    let miss = Ray::new(Vec3::new(3.0, 0.0, 5.0), -Vec3::Z).unwrap();
    assert!(miss.intersect_aabb(&unit).is_none());
    let hit = ray
        .intersect_triangle(
            Vec3::new(-1.0, -1.0, 0.0),
            Vec3::new(1.0, -1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        )
        .unwrap();
    assert!((hit.t - 5.0).abs() < EPS);
    // Behind the origin: no hit.
    let back = Ray::new(Vec3::new(0.0, 0.0, -5.0), -Vec3::Z).unwrap();
    assert!(back
        .intersect_triangle(
            Vec3::new(-1.0, -1.0, 0.0),
            Vec3::new(1.0, -1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0)
        )
        .is_none());
}

#[test]
fn click_in_the_middle_picks_the_front_box() {
    let mut scene = Scene::new();
    let cube = Aabb::from_center_half(Vec3::ZERO, Vec3::splat(0.5));
    let back = scene.add(
        Node::new("back")
            .with_bounds(cube)
            .with_translation(Vec3::new(0.0, 0.0, -3.0)),
    );
    let front = scene.add(Node::new("front").with_bounds(cube));
    let hidden = scene.add(
        Node::new("hidden")
            .with_bounds(cube)
            .with_translation(Vec3::new(0.0, 0.0, 2.0))
            .with_visible(false),
    );
    let camera = Camera::perspective(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, 45.0);
    let ray = camera.ray_from_pixel(400.0, 300.0, 800.0, 600.0).unwrap();
    let hit = scene.raycast(&ray).unwrap();
    assert_eq!(hit.node, front);
    assert!(
        (hit.distance - 4.5).abs() < 1e-3,
        "distance {}",
        hit.distance
    );
    assert!(hit.point.abs_diff_eq(Vec3::new(0.0, 0.0, 0.5), 1e-3));
    // A click at the top left corner misses everything.
    let corner = camera.ray_from_pixel(0.0, 0.0, 800.0, 600.0).unwrap();
    assert!(scene.raycast(&corner).is_none());
    // Hiding the front box exposes the back one.
    assert!(scene.update(front, |n| n.set_visible(false)));
    assert_eq!(scene.raycast(&ray).unwrap().node, back);
    let _ = hidden;
}

#[test]
fn rotated_and_scaled_node_is_picked_in_world_units() {
    let mut scene = Scene::new();
    let n = scene.add(
        Node::new("slab")
            .with_bounds(Aabb::from_center_half(Vec3::ZERO, Vec3::new(1.0, 0.1, 1.0)))
            .with_transform(
                Transform::from_translation(Vec3::new(0.0, 0.0, -1.0))
                    .with_rotation(Quat::from_axis_angle(Vec3::X, FRAC_PI_2))
                    .with_scale(Vec3::splat(2.0)),
            ),
    );
    // After the rotation the thin side faces +Z: front face at z = -1 + 0.2.
    let ray = Ray::new(Vec3::new(0.0, 0.0, 10.0), -Vec3::Z).unwrap();
    let hit = scene.raycast(&ray).unwrap();
    assert_eq!(hit.node, n);
    assert!(
        (hit.distance - 10.8).abs() < 1e-3,
        "distance {}",
        hit.distance
    );
    let b = scene.bounds().unwrap();
    assert!(b.min.abs_diff_eq(Vec3::new(-2.0, -2.0, -1.2), 1e-3));
    assert!(b.max.abs_diff_eq(Vec3::new(2.0, 2.0, -0.8), 1e-3));
    assert_eq!(scene.world_bounds(n), Some(b));
}

#[test]
fn orthographic_rays_are_parallel() {
    let cam = Camera::orthographic(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, 4.0);
    let a = cam.ray_from_pixel(0.0, 0.0, 100.0, 100.0).unwrap();
    let b = cam.ray_from_pixel(100.0, 100.0, 100.0, 100.0).unwrap();
    assert!(a.direction.abs_diff_eq(b.direction, EPS));
    assert!(a.origin.abs_diff_eq(Vec3::new(-2.0, 2.0, a.origin.z), 1e-3));
}

#[test]
fn a_clone_of_a_scene_has_its_own_id() {
    let mut original = Scene::new();
    original.add(Node::new("box"));
    let copy = original.clone();
    let second_copy = original.clone();
    assert_ne!(
        copy.uid(),
        original.uid(),
        "a clone must not share the id of the scene it came from"
    );
    assert_ne!(
        copy.uid(),
        second_copy.uid(),
        "two clones must not share an id"
    );
}
