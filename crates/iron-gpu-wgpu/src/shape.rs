//! Corner geometry. The type and its distance field live in
//! `md3-design` (`md3_design::shape`); this path keeps working. The renderer
//! encodes it into the instance with [`CornerGeometry::shader_flag`].

pub use md3_design::shape::CornerGeometry;
