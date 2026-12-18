//! Where the planes of a frame are inside the decoder's buffer.

use crate::video_yuv::Matrix;

/// Plane layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Layout {
    /// Y, then U and V interleaved (`COLOR_FormatYUV420SemiPlanar`).
    Nv12,
    /// Y, U and V in separate planes (`COLOR_FormatYUV420Planar`).
    I420,
}

impl Layout {
    /// MediaCodec's `color-format`. The flexible one (`0x7F420888`) comes out
    /// as NV12 on Codec2 decoders; vendor formats give `None`.
    pub fn from_color_format(format: i32) -> Option<Self> {
        match format {
            21 | 39 | 0x7F42_0888 => Some(Self::Nv12),
            19 | 20 => Some(Self::I420),
            _ => None,
        }
    }
}

/// An 8-bit YUV 4:2:0 frame, as the decoder delivered it.
#[derive(Debug, Clone, Copy)]
pub struct PlaneFrame<'a> {
    /// Bytes of the output buffer.
    pub data: &'a [u8],
    /// Plane layout.
    pub layout: Layout,
    /// Bytes per row of the Y plane (and of the interleaved UV in NV12).
    pub stride: usize,
    /// Rows reserved for the Y plane before the chrominance.
    pub slice_height: usize,
    /// Visible area: left column.
    pub left: usize,
    /// Visible area: top row.
    pub top: usize,
    /// Visible area: width.
    pub width: usize,
    /// Visible area: height.
    pub height: usize,
    /// Color matrix.
    pub matrix: Matrix,
    /// Full range (0..255) instead of limited (16..235).
    pub full_range: bool,
}

/// A frame that cannot be uploaded.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum YuvError {
    /// Visible width or height is zero.
    Empty,
    /// The visible area does not fit in the plane (it exceeds the row or the
    /// reserved height).
    OutOfBounds,
    /// The buffer is smaller than the planes require.
    TooShort {
        /// Bytes needed.
        needed: usize,
        /// Bytes received.
        got: usize,
    },
}

impl std::fmt::Display for YuvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => write!(f, "frame has no visible area"),
            Self::OutOfBounds => write!(f, "visible area is outside the planes"),
            Self::TooShort { needed, got } => {
                write!(f, "buffer of {got} bytes, the planes need {needed}")
            }
        }
    }
}

impl std::error::Error for YuvError {}

/// A plane to upload: start in the buffer, bytes per row and size in texels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Plane {
    pub offset: usize,
    pub bytes_per_row: usize,
    pub width: u32,
    pub height: u32,
    /// Bytes per texel (1 for `R8`, 2 for `Rg8`).
    pub texel: usize,
}

impl Plane {
    /// Last used byte + 1.
    fn end(&self) -> usize {
        self.offset
            + self.bytes_per_row * (self.height as usize).saturating_sub(1)
            + self.width as usize * self.texel
    }
}

impl PlaneFrame<'_> {
    /// Visible chroma size (half, rounded up).
    fn chroma_size(&self) -> (usize, usize) {
        (self.width.div_ceil(2), self.height.div_ceil(2))
    }

    /// Planes of the visible area: Y and, in NV12, UV; in I420, U and V.
    pub(crate) fn planes(&self) -> Result<Vec<Plane>, YuvError> {
        if self.width == 0 || self.height == 0 {
            return Err(YuvError::Empty);
        }
        let fits = |start: usize, len: usize, limit: usize| {
            start.checked_add(len).is_some_and(|end| end <= limit)
        };
        // Absurd sizes coming from the decoder become an error, not an overflow
        // of `usize` (the sums below fit: the whole plane fits in memory).
        if !fits(self.left, self.width, self.stride)
            || !fits(self.top, self.height, self.slice_height)
            || self
                .stride
                .checked_mul(self.slice_height.saturating_mul(2))
                .is_none()
        {
            return Err(YuvError::OutOfBounds);
        }
        let to_u32 = |value: usize| u32::try_from(value).map_err(|_| YuvError::OutOfBounds);
        let (cw, ch) = self.chroma_size();
        let luma = Plane {
            offset: self.top * self.stride + self.left,
            bytes_per_row: self.stride,
            width: to_u32(self.width)?,
            height: to_u32(self.height)?,
            texel: 1,
        };
        let chroma_base = self.stride * self.slice_height;
        let chroma_rows = self.slice_height.div_ceil(2);
        let planes = match self.layout {
            Layout::Nv12 => vec![
                luma,
                Plane {
                    offset: chroma_base + (self.top / 2) * self.stride + (self.left / 2) * 2,
                    bytes_per_row: self.stride,
                    width: to_u32(cw)?,
                    height: to_u32(ch)?,
                    texel: 2,
                },
            ],
            Layout::I420 => {
                let half = self.stride / 2;
                let start = (self.top / 2) * half + self.left / 2;
                let v_base = chroma_base + half * chroma_rows;
                let chroma = |base: usize| -> Result<Plane, YuvError> {
                    Ok(Plane {
                        offset: base + start,
                        bytes_per_row: half,
                        width: to_u32(cw)?,
                        height: to_u32(ch)?,
                        texel: 1,
                    })
                };
                vec![luma, chroma(chroma_base)?, chroma(v_base)?]
            }
        };
        let needed = planes.iter().map(Plane::end).max().unwrap_or(0);
        if self.data.len() < needed {
            return Err(YuvError::TooShort {
                needed,
                got: self.data.len(),
            });
        }
        Ok(planes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(data: &[u8], layout: Layout) -> PlaneFrame<'_> {
        PlaneFrame {
            data,
            layout,
            stride: 8,
            slice_height: 4,
            left: 0,
            top: 0,
            width: 6,
            height: 4,
            matrix: Matrix::Bt601,
            full_range: false,
        }
    }

    #[test]
    fn nv12_planes_follow_stride_and_slice_height() {
        let data = vec![0; 8 * 4 + 8 * 2];
        let planes = frame(&data, Layout::Nv12).planes();
        assert_eq!(
            planes.as_deref().map(|p| p[1]),
            Ok(Plane {
                offset: 32,
                bytes_per_row: 8,
                width: 3,
                height: 2,
                texel: 2
            })
        );
        assert_eq!(
            frame(&data[..40], Layout::Nv12).planes(),
            Err(YuvError::TooShort {
                needed: 8 * 4 + 8 + 6,
                got: 40
            })
        );
    }

    #[test]
    fn i420_has_two_half_stride_chroma_planes_and_crop_moves_them() {
        let data = vec![0; 8 * 4 + 2 * 4 * 2];
        let mut cropped = frame(&data, Layout::I420);
        cropped.left = 2;
        cropped.top = 2;
        cropped.width = 4;
        cropped.height = 2;
        let planes = cropped.planes().unwrap_or_default();
        assert_eq!(planes.len(), 3);
        assert_eq!(planes[0].offset, 2 * 8 + 2);
        assert_eq!(planes[1].offset, 32 + 4 + 1);
        assert_eq!(planes[2].offset, 32 + 8 + 4 + 1);
        assert_eq!(planes[2].bytes_per_row, 4);
    }

    #[test]
    fn empty_or_outside_areas_are_rejected() {
        let data = vec![0; 64];
        let mut empty = frame(&data, Layout::Nv12);
        empty.width = 0;
        assert_eq!(empty.planes(), Err(YuvError::Empty));
        let mut wide = frame(&data, Layout::Nv12);
        wide.left = 4;
        assert_eq!(wide.planes(), Err(YuvError::OutOfBounds));
        let mut huge = frame(&data, Layout::I420);
        huge.left = usize::MAX;
        assert_eq!(huge.planes(), Err(YuvError::OutOfBounds));
        let mut tall = frame(&data, Layout::Nv12);
        tall.stride = usize::MAX / 2;
        tall.slice_height = usize::MAX / 2;
        assert_eq!(tall.planes(), Err(YuvError::OutOfBounds));
        assert_eq!(Layout::from_color_format(0x7F42_0888), Some(Layout::Nv12));
        assert_eq!(Layout::from_color_format(19), Some(Layout::I420));
        assert_eq!(Layout::from_color_format(0x7FA3_0C04), None);
    }
}
