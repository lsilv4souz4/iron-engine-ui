//! The error of the GPU renderers ([`MaterialComposer`](crate::MaterialComposer)
//! and [`OrderedRenderer`](crate::OrderedRenderer)).

/// Why a renderer could not be created, configured or could not encode a frame.
#[derive(Debug)]
#[non_exhaustive]
pub enum RenderError {
    /// The intermediate format is not one of
    /// [`INTERMEDIATE_FORMATS`](crate::material::INTERMEDIATE_FORMATS).
    UnsupportedIntermediateFormat {
        /// The rejected format.
        format: wgpu::TextureFormat,
    },
    /// The device reported an error while the renderer created its resources
    /// (an unsupported format or feature, out of memory).
    Gpu(wgpu::Error),
    /// The scene target is empty, larger than the device allows or over the
    /// texture budget.
    SceneOverBudget {
        /// The requested size in pixels.
        size: [u32; 2],
        /// The texture budget in bytes.
        budget_bytes: u64,
    },
    /// A resize asks for an empty target, one larger than the device allows or
    /// one over the texture budget.
    ResizeOverBudget {
        /// The requested size in pixels.
        size: [u32; 2],
        /// The texture budget in bytes.
        budget_bytes: u64,
    },
    /// The scratch textures of a blur do not fit the texture budget.
    BlurRegionOverBudget {
        /// The bytes the region needs.
        requested_bytes: u64,
    },
    /// The blur pool capacity is outside `1..=16`.
    BlurPoolCapacity {
        /// The rejected capacity.
        capacity: usize,
    },
    /// An opacity region is empty, outside the scene or deeper than the open layers.
    InvalidOpacityRegion {
        /// The rejected `[x, y, w, h]`.
        region: [u32; 4],
        /// The requested nesting depth.
        depth: usize,
    },
    /// An opacity layer does not fit the texture budget.
    OpacityLayerOverBudget {
        /// The layer size in pixels.
        size: [u32; 2],
    },
    /// The material geometry or style holds a non-finite or degenerate value,
    /// or more than 32 clips.
    InvalidMaterial,
    /// The material transform cannot be inverted.
    SingularTransform,
    /// The output view is the composer's own scene texture.
    OutputAliasesSource,
    /// A viewport size with a zero dimension.
    InvalidViewportSize {
        /// The rejected size.
        size: [u32; 2],
    },
    /// The frame size has a zero dimension or the scale is not a positive finite number.
    InvalidViewportGeometry {
        /// The frame size.
        size: [u32; 2],
        /// The frame scale.
        scale: f32,
    },
    /// The clear color holds a non-finite component.
    InvalidClearColor,
    /// The frame's vertex uploads exceed the device's buffer limit.
    UploadOverLimit {
        /// The bytes the frame needs.
        upload_bytes: u64,
    },
    /// The queue refused the frame's upload buffer.
    UploadRejected,
    /// The GPU profiler could not be created.
    Profiler(crate::GpuProfilerError),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsupportedIntermediateFormat { format } => {
                write!(f, "Unsupported material intermediate format {format:?}")
            }
            Self::Gpu(error) => error.fmt(f),
            Self::SceneOverBudget { size, budget_bytes } => write!(
                f,
                "Material scene exceeds size/budget ({}x{} in {budget_bytes} bytes)",
                size[0], size[1]
            ),
            Self::ResizeOverBudget { size, budget_bytes } => write!(
                f,
                "Material resize exceeds size/budget ({}x{} in {budget_bytes} bytes)",
                size[0], size[1]
            ),
            Self::BlurRegionOverBudget { requested_bytes } => write!(
                f,
                "Material region exceeds texture budget ({requested_bytes} bytes)"
            ),
            Self::BlurPoolCapacity { capacity } => {
                write!(f, "Blur pool capacity must be 1..=16, got {capacity}")
            }
            Self::InvalidOpacityRegion { region, depth } => {
                write!(f, "Invalid opacity region ({region:?} at depth {depth})")
            }
            Self::OpacityLayerOverBudget { size } => write!(
                f,
                "Opacity layer exceeds material budget ({}x{})",
                size[0], size[1]
            ),
            Self::InvalidMaterial => f.write_str("Invalid material geometry/style"),
            Self::SingularTransform => f.write_str("Singular material transform"),
            Self::OutputAliasesSource => f.write_str("Material output aliases its source"),
            Self::InvalidViewportSize { size } => {
                write!(f, "Invalid ordered viewport size ({}x{})", size[0], size[1])
            }
            Self::InvalidViewportGeometry { size, scale } => write!(
                f,
                "Invalid ordered viewport geometry ({}x{} at scale {scale})",
                size[0], size[1]
            ),
            Self::InvalidClearColor => f.write_str("Invalid ordered clear color"),
            Self::UploadOverLimit { upload_bytes } => write!(
                f,
                "Scene vertex uploads exceed device buffer limit ({upload_bytes} bytes)"
            ),
            Self::UploadRejected => f.write_str("Ordered frame upload rejected by the queue"),
            Self::Profiler(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for RenderError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Gpu(error) => Some(error),
            Self::Profiler(error) => Some(error),
            _ => None,
        }
    }
}

impl From<crate::GpuProfilerError> for RenderError {
    fn from(error: crate::GpuProfilerError) -> Self {
        Self::Profiler(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_errors_keep_their_data_and_text() {
        let err = RenderError::BlurPoolCapacity { capacity: 17 };
        assert!(matches!(
            err,
            RenderError::BlurPoolCapacity { capacity: 17 }
        ));
        assert_eq!(err.to_string(), "Blur pool capacity must be 1..=16, got 17");
        assert_eq!(
            RenderError::InvalidViewportSize { size: [0, 4] }.to_string(),
            "Invalid ordered viewport size (0x4)"
        );
        assert_eq!(
            RenderError::SceneOverBudget {
                size: [64, 64],
                budget_bytes: 1
            }
            .to_string(),
            "Material scene exceeds size/budget (64x64 in 1 bytes)"
        );
        assert_eq!(
            RenderError::UnsupportedIntermediateFormat {
                format: wgpu::TextureFormat::R8Unorm
            }
            .to_string(),
            "Unsupported material intermediate format R8Unorm"
        );
        assert_eq!(
            RenderError::InvalidClearColor.to_string(),
            "Invalid ordered clear color"
        );
        let profiler = RenderError::from(crate::GpuProfilerError::SlotCount { max_in_flight: 0 });
        assert_eq!(
            profiler.to_string(),
            "GPU profile slots must be 1..=64, got 0"
        );
        assert!(std::error::Error::source(&profiler).is_some());
    }
}
