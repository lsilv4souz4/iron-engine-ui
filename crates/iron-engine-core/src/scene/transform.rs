//! Re-export of the transform types, which live in `iron-semantics` (E2).

pub use iron_semantics::geometry::{
    intersect_polygon, polygon_clips, rect_polygon, subtract_polygon, Affine2, Projective2, Tilt,
    TransformClip,
};
