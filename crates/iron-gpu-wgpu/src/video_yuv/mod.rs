//! YUV video frames to RGB on the GPU (formerly the crate `iron-video-yuv`).
//!
//! YUV 4:2:0 frames (NV12 and I420, the two that Android's MediaCodec
//! delivers) converted to RGB on the GPU. The planes are uploaded as they
//! come from the decoder (luma in `R8Unorm`, chroma in `Rg8Unorm` or two
//! `R8Unorm`), and a draw pass applies the color matrix and scales to the
//! target.
//!
//! This is an intermediate step. The zero-copy path (the decoder's
//! image imported as a texture) depends on external textures in Vulkan and
//! OpenGL ES, which wgpu 30 does not have yet (`Features::EXTERNAL_TEXTURE`
//! covers only DX12 and Metal). Until then, this takes the color conversion
//! and the downscaling off the CPU and uploads 1.5 bytes per pixel instead of
//! 4.
//!
//! The target must be a **non**-sRGB format (`Rgba8Unorm`, `Bgra8Unorm`): the
//! video already has gamma applied and is output as is.

mod color;
mod converter;
mod frame;

pub use color::{coefficients, yuv_to_rgb, Matrix};
pub use converter::{ChromaSiting, YuvConverter};
pub use frame::{Layout, PlaneFrame, YuvError};

/// Compiles and runs the README's Rust blocks of the crate as doctests.
#[cfg(doctest)]
#[doc = include_str!("../../README.md")]
struct ReadmeDoctests;
