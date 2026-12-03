//! # Coordinate and Scale System (HiDPI)
//!
//! Strict separation between physical pixels (GPU framebuffer/winit) and
//! logical units (dp) used for layout and drawing.

#[derive(Debug, Clone, Copy, PartialEq, Default)]
/// A point in physical pixels (device pixels of the framebuffer).
pub struct PhysicalPoint {
    /// Horizontal position in physical pixels.
    pub x: f32,
    /// Vertical position in physical pixels.
    pub y: f32,
}

impl PhysicalPoint {
    /// Creates a point from physical pixel coordinates.
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// Converts to logical units (dp) using `scale_factor`.
    pub fn to_logical(self, scale_factor: f32) -> LogicalPoint {
        let sf = if scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };
        LogicalPoint::new(self.x / sf, self.y / sf)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// A size in physical pixels.
pub struct PhysicalSize {
    /// Width in physical pixels.
    pub width: u32,
    /// Height in physical pixels.
    pub height: u32,
}

impl PhysicalSize {
    /// Creates a size from physical pixel dimensions.
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    /// Converts to logical units (dp) using `scale_factor`.
    pub fn to_logical(self, scale_factor: f32) -> LogicalSize {
        let sf = if scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };
        LogicalSize::new(self.width as f32 / sf, self.height as f32 / sf)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
/// A point in logical units (dp), independent of the screen density.
pub struct LogicalPoint {
    /// Horizontal position in dp.
    pub x: f32,
    /// Vertical position in dp.
    pub y: f32,
}

impl LogicalPoint {
    /// Creates a point from logical coordinates.
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// Converts to physical pixels using `scale_factor`.
    pub fn to_physical(self, scale_factor: f32) -> PhysicalPoint {
        PhysicalPoint::new(self.x * scale_factor, self.y * scale_factor)
    }

    /// Expresses this point relative to `origin`.
    pub fn to_local(self, origin: LogicalPoint) -> LocalPoint {
        LocalPoint::new(self.x - origin.x, self.y - origin.y)
    }

    /// Euclidean distance to `other`, in dp.
    pub fn distance_to(self, other: LogicalPoint) -> f32 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        (dx * dx + dy * dy).sqrt()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
/// A size in logical units (dp).
pub struct LogicalSize {
    /// Width in dp.
    pub width: f32,
    /// Height in dp.
    pub height: f32,
}

impl LogicalSize {
    /// Creates a size from logical dimensions.
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }

    /// Converts to physical pixels using `scale_factor`.
    pub fn to_physical(self, scale_factor: f32) -> PhysicalSize {
        PhysicalSize::new(
            (self.width * scale_factor).round() as u32,
            (self.height * scale_factor).round() as u32,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
/// A point relative to a local origin, in dp.
pub struct LocalPoint {
    /// Horizontal position relative to the origin, in dp.
    pub x: f32,
    /// Vertical position relative to the origin, in dp.
    pub y: f32,
}

impl LocalPoint {
    /// Creates a local point from its coordinates.
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dpi_scale_roundtrip() {
        let scale = 1.5;
        let physical = PhysicalPoint::new(150.0, 300.0);
        let logical = physical.to_logical(scale);
        assert_eq!(logical, LogicalPoint::new(100.0, 200.0));

        let back_phys = logical.to_physical(scale);
        assert_eq!(back_phys, physical);
    }

    #[test]
    fn test_logical_distance() {
        let p1 = LogicalPoint::new(0.0, 0.0);
        let p2 = LogicalPoint::new(3.0, 4.0);
        assert_eq!(p1.distance_to(p2), 5.0);
    }
}
