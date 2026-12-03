//! WebP decoding (feature `image-png`, the in-house decoders), RFC 9649.
//!
//! * **Container**: the simple lossy (`VP8 `) and lossless (`VP8L`) files and
//!   the extended format (`VP8X`) with an `ALPH` chunk; `ICCP`, `EXIF`,
//!   `XMP ` and unknown chunks are skipped. The color profile is not applied.
//! * **Lossless** ([`lossless`]): prefix codes, color cache, LZ77 and the four
//!   transforms. Output is bit-exact.
//! * **Lossy** ([`lossy`]): VP8 key frames, converted to RGB like libwebp
//!   (fancy upsampling, BT.601), so the output matches `dwebp`.
//! * **Alpha**: raw or lossless-compressed, with the horizontal, vertical
//!   and gradient filters. The "level reduction" hint is informative and,
//!   as in libwebp's default, not used for dithering.
//! * **Animation**: only the **first frame** is decoded, placed on a
//!   transparent canvas of the animation's size (what libwebp's animation
//!   decoder shows first). Later frames are ignored.
//!
//! Dimensions are checked against [`DecodeLimits`] before anything is
//! allocated, every length comes from the file and is checked before use,
//! and malformed or truncated input returns an error, never panics.

mod lossless;
mod lossy;
#[rustfmt::skip]
#[allow(clippy::all)]
mod tables;

use super::{DecodeLimits, ImageError, RgbaImage};

/// `true` when `bytes` starts like a WebP file (`RIFF....WEBP`).
pub fn is_webp(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP"
}

/// One RIFF chunk: FourCC and payload (without the padding byte).
struct Chunk<'a> {
    id: [u8; 4],
    data: &'a [u8],
}

/// Splits `data` into chunks. A chunk that claims more bytes than remain is
/// an error (truncated file).
fn chunks(mut data: &[u8]) -> impl Iterator<Item = Result<Chunk<'_>, ImageError>> {
    std::iter::from_fn(move || {
        if data.is_empty() {
            return None;
        }
        if data.len() < 8 {
            data = &[];
            return Some(Err(ImageError::Truncated));
        }
        let id = [data[0], data[1], data[2], data[3]];
        let size = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
        // `size` fits the slice only if it is below `data.len()`, so the
        // sums below cannot overflow (also on 32-bit targets).
        let Some(payload) = data.get(8..).and_then(|rest| rest.get(..size)) else {
            data = &[];
            return Some(Err(ImageError::Truncated));
        };
        // Odd sizes are padded to even; a missing final pad byte is tolerated.
        let next = (8 + size + (size & 1)).min(data.len());
        data = &data[next..];
        Some(Ok(Chunk { id, data: payload }))
    })
}

/// The RIFF body after `WEBP`, cut to the size the header declares.
fn riff_body(bytes: &[u8]) -> Result<&[u8], ImageError> {
    if !is_webp(bytes) {
        return Err(ImageError::BadSignature);
    }
    let riff = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    if riff < 12 {
        return Err(ImageError::BadHeader("RIFF size"));
    }
    // Bytes after the RIFF chunk are ignored; a shorter file is truncated.
    let end = 8usize.checked_add(riff).ok_or(ImageError::TooLarge)?;
    bytes.get(12..end).ok_or(ImageError::Truncated)
}

fn u24(b: &[u8]) -> u32 {
    u32::from(b[0]) | (u32::from(b[1]) << 8) | (u32::from(b[2]) << 16)
}

/// The image bitstream of a frame plus its optional alpha chunk.
struct Frame<'a> {
    alpha: Option<&'a [u8]>,
    lossless: bool,
    data: &'a [u8],
}

impl Frame<'_> {
    fn dimensions(&self) -> Result<(u32, u32), ImageError> {
        if self.lossless {
            let h = lossless::header(self.data)?;
            Ok((h.width, h.height))
        } else {
            let h = lossy::header(self.data)?;
            Ok((h.width, h.height))
        }
    }

    /// Decodes into straight RGBA8, checking the limits first.
    fn decode(&self, limits: &DecodeLimits) -> Result<(u32, u32, Vec<u8>), ImageError> {
        if self.lossless {
            let h = lossless::header(self.data)?;
            limits.check(h.width, h.height)?;
            let argb = lossless::decode_argb(self.data, h)?;
            let mut rgba = Vec::with_capacity(argb.len() * 4);
            for p in argb {
                rgba.extend_from_slice(&[
                    (p >> 16) as u8,
                    (p >> 8) as u8,
                    p as u8,
                    (p >> 24) as u8,
                ]);
            }
            Ok((h.width, h.height, rgba))
        } else {
            let h = lossy::header(self.data)?;
            limits.check(h.width, h.height)?;
            let mut rgba = lossy::decode_rgba(self.data, h)?;
            if let Some(alpha) = self.alpha {
                let a = decode_alpha(alpha, h.width as usize, h.height as usize)?;
                for (px, a) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(a) {
                    px[3] = a;
                }
            }
            Ok((h.width, h.height, rgba))
        }
    }
}

/// Collects the optional `ALPH` and the `VP8 `/`VP8L` chunk from a list of
/// chunks (a still extended image or an animation frame).
fn find_frame<'a>(
    list: impl Iterator<Item = Result<Chunk<'a>, ImageError>>,
) -> Result<Frame<'a>, ImageError> {
    let mut alpha = None;
    for chunk in list {
        let chunk = chunk?;
        match &chunk.id {
            b"ALPH" => {
                // Only the first one counts (libwebp).
                if alpha.is_none() {
                    alpha = Some(chunk.data);
                }
            }
            b"VP8 " => {
                return Ok(Frame {
                    alpha,
                    lossless: false,
                    data: chunk.data,
                })
            }
            b"VP8L" => {
                // The lossless bitstream carries its own alpha.
                return Ok(Frame {
                    alpha: None,
                    lossless: true,
                    data: chunk.data,
                });
            }
            _ => {}
        }
    }
    Err(ImageError::BadData("WebP without an image bitstream"))
}

/// Decodes an `ALPH` chunk into `width * height` alpha values.
fn decode_alpha(data: &[u8], width: usize, height: usize) -> Result<Vec<u8>, ImageError> {
    let (&head, stream) = data.split_first().ok_or(ImageError::Truncated)?;
    let method = head & 3;
    let filter = (head >> 2) & 3;
    let pre_processing = (head >> 4) & 3;
    if pre_processing > 1 {
        return Err(ImageError::BadData("alpha pre-processing"));
    }
    let len = width * height;
    let mut values = match method {
        0 => stream.get(..len).ok_or(ImageError::Truncated)?.to_vec(),
        1 => lossless::decode_alpha_stream(stream, width, height)?,
        _ => return Err(ImageError::BadData("alpha compression")),
    };
    // Inverse filtering, in place, row by row.
    for y in 0..height {
        let row = y * width;
        for x in 0..width {
            let i = row + x;
            let pred = match (filter, x, y) {
                (0, _, _) | (_, 0, 0) => 0,
                // First row: the left neighbor; first column: the one above.
                (_, _, 0) => values[i - 1],
                (_, 0, _) => values[i - width],
                (1, _, _) => values[i - 1],
                (2, _, _) => values[i - width],
                _ => {
                    let (a, b, c) = (
                        i32::from(values[i - 1]),
                        i32::from(values[i - width]),
                        i32::from(values[i - width - 1]),
                    );
                    (a + b - c).clamp(0, 255) as u8
                }
            };
            values[i] = values[i].wrapping_add(pred);
        }
    }
    Ok(values)
}

/// The extended header: flags and canvas size.
struct Extended {
    animation: bool,
    width: u32,
    height: u32,
}

fn extended(data: &[u8]) -> Result<Extended, ImageError> {
    if data.len() < 10 {
        return Err(ImageError::BadHeader("VP8X size"));
    }
    Ok(Extended {
        animation: data[0] & 0x02 != 0,
        width: u24(&data[4..7]) + 1,
        height: u24(&data[7..10]) + 1,
    })
}

/// Pixel size from the headers, without decoding (`None` if not a valid
/// WebP header).
pub fn webp_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let body = riff_body(bytes).ok()?;
    let first = chunks(body).next()?.ok()?;
    match &first.id {
        b"VP8X" => extended(first.data).ok().map(|e| (e.width, e.height)),
        b"VP8 " => lossy::header(first.data).ok().map(|h| (h.width, h.height)),
        b"VP8L" => lossless::header(first.data)
            .ok()
            .map(|h| (h.width, h.height)),
        _ => None,
    }
}

/// Decodes a WebP file (lossy, lossless, with alpha; the first frame of an
/// animation) into straight RGBA8.
pub fn decode_webp(bytes: &[u8], limits: &DecodeLimits) -> Result<RgbaImage, ImageError> {
    let body = riff_body(bytes)?;
    let mut list = chunks(body);
    let first = list.next().ok_or(ImageError::Truncated)??;
    let (width, height, pixels) = match &first.id {
        b"VP8 " => Frame {
            alpha: None,
            lossless: false,
            data: first.data,
        }
        .decode(limits)?,
        b"VP8L" => Frame {
            alpha: None,
            lossless: true,
            data: first.data,
        }
        .decode(limits)?,
        b"VP8X" => {
            let ext = extended(first.data)?;
            limits.check(ext.width, ext.height)?;
            if ext.animation {
                first_animation_frame(list, &ext, limits)?
            } else {
                let frame = find_frame(list)?;
                if frame.dimensions()? != (ext.width, ext.height) {
                    return Err(ImageError::BadHeader("canvas and image sizes differ"));
                }
                frame.decode(limits)?
            }
        }
        _ => return Err(ImageError::BadHeader("unknown WebP chunk")),
    };
    RgbaImage::from_rgba(width, height, pixels)
}

/// The first `ANMF` frame on a transparent canvas.
fn first_animation_frame<'a>(
    list: impl Iterator<Item = Result<Chunk<'a>, ImageError>>,
    ext: &Extended,
    limits: &DecodeLimits,
) -> Result<(u32, u32, Vec<u8>), ImageError> {
    for chunk in list {
        let chunk = chunk?;
        if &chunk.id != b"ANMF" {
            continue;
        }
        if chunk.data.len() < 16 {
            return Err(ImageError::Truncated);
        }
        let d = chunk.data;
        let x = u24(&d[0..3]) * 2;
        let y = u24(&d[3..6]) * 2;
        let fw = u24(&d[6..9]) + 1;
        let fh = u24(&d[9..12]) + 1;
        if u64::from(x) + u64::from(fw) > u64::from(ext.width)
            || u64::from(y) + u64::from(fh) > u64::from(ext.height)
        {
            return Err(ImageError::BadHeader("animation frame outside the canvas"));
        }
        let frame = find_frame(chunks(&d[16..]))?;
        if frame.dimensions()? != (fw, fh) {
            return Err(ImageError::BadHeader("animation frame size"));
        }
        let (_, _, pixels) = frame.decode(limits)?;
        let (cw, x, y, fw) = (ext.width as usize, x as usize, y as usize, fw as usize);
        let mut canvas = vec![0u8; cw * ext.height as usize * 4];
        for (row, src) in pixels.chunks_exact(fw * 4).enumerate() {
            let at = ((y + row) * cw + x) * 4;
            canvas[at..at + fw * 4].copy_from_slice(src);
        }
        return Ok((ext.width, ext.height, canvas));
    }
    Err(ImageError::BadData("animation without frames"))
}
