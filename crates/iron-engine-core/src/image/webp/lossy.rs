//! VP8 key frames, the WebP lossy bitstream (RFC 6386, intra only).
//!
//! Boolean entropy decoder, frame header (segments, loop-filter deltas,
//! quantizer deltas, token partitions and probability updates), intra mode
//! parsing (16x16, 4x4 and chroma), coefficient tokens, the inverse WHT and
//! DCT, intra prediction, the simple and normal loop filters, and the
//! YUV 4:2:0 to RGB conversion of libwebp (the "fancy" bilinear chroma
//! upsampling and its 14-bit fixed-point BT.601 matrix), so the output is
//! the same as `dwebp`'s.
//!
//! Every decision and table follows libwebp's decoder, which is
//! bit-exact with the VP8 reference: valid files decode identically, and a
//! partition that runs out of data is an error (as in libwebp), never a
//! read out of bounds.

use super::super::ImageError;
use super::tables::{AC_QUANT, COEFF_UPDATE_PROBS, DC_QUANT, DEFAULT_COEFF_PROBS, KF_BMODE_PROBS};

/// Coefficient position to band.
const BANDS: [usize; 17] = [0, 1, 2, 3, 6, 4, 5, 6, 6, 6, 6, 6, 6, 6, 6, 7, 0];
/// Coefficient position (zigzag) to raster index.
const ZIGZAG: [usize; 16] = [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15];
const CAT3456: [&[u8]; 4] = [
    &[173, 148, 140],
    &[176, 155, 140, 135],
    &[180, 157, 141, 134, 130],
    &[254, 254, 243, 230, 196, 177, 153, 140, 133, 130, 129],
];

/// Intra modes (shared numbering of 16x16 / chroma and 4x4 modes).
const DC_PRED: u8 = 0;
const TM_PRED: u8 = 1;
const V_PRED: u8 = 2;
const H_PRED: u8 = 3;
/// 4x4 modes after the four shared ones (RFC 6386 numbering).
const B_LD_PRED: u8 = 4;
const B_RD_PRED: u8 = 5;
const B_VR_PRED: u8 = 6;
const B_VL_PRED: u8 = 7;
const B_HD_PRED: u8 = 8;
const B_HU_PRED: u8 = 9;

/// The 4x4 mode tree of RFC 6386 (section 11.2): positive entries are the
/// next node, others are `-mode`.
const BMODE_TREE: [i8; 18] = [
    -(DC_PRED as i8),
    2,
    -(TM_PRED as i8),
    4,
    -(V_PRED as i8),
    6,
    8,
    12,
    -(H_PRED as i8),
    10,
    -(B_RD_PRED as i8),
    -(B_VR_PRED as i8),
    -(B_LD_PRED as i8),
    14,
    -(B_VL_PRED as i8),
    16,
    -(B_HD_PRED as i8),
    -(B_HU_PRED as i8),
];

/// The boolean decoder of RFC 6386 section 7, buffered like libwebp's, so
/// running out of data is detected exactly where libwebp detects it.
struct BoolDecoder<'a> {
    data: &'a [u8],
    pos: usize,
    value: u64,
    /// Range minus one, in `127..=254` between reads.
    range: u32,
    /// Bits of `value` beyond the current 8-bit window (negative: reload).
    bits: i32,
    eof: bool,
}

impl<'a> BoolDecoder<'a> {
    fn new(data: &'a [u8]) -> Self {
        let mut d = Self {
            data,
            pos: 0,
            value: 0,
            range: 254,
            bits: -8,
            eof: false,
        };
        d.load();
        d
    }

    fn load(&mut self) {
        if let Some(chunk) = self.data.get(self.pos..self.pos + 7) {
            for &b in chunk {
                self.value = (self.value << 8) | u64::from(b);
            }
            self.pos += 7;
            self.bits += 56;
        } else if let Some(&b) = self.data.get(self.pos) {
            self.value = (self.value << 8) | u64::from(b);
            self.pos += 1;
            self.bits += 8;
        } else if !self.eof {
            self.value <<= 8;
            self.bits += 8;
            self.eof = true;
        } else {
            self.bits = 0;
        }
    }

    #[inline]
    fn bit(&mut self, prob: u8) -> bool {
        let mut range = self.range;
        if self.bits < 0 {
            self.load();
        }
        let pos = self.bits as u32;
        let split = (range * u32::from(prob)) >> 8;
        let value = (self.value >> pos) as u32;
        let bit = value > split;
        if bit {
            range -= split;
            self.value -= u64::from(split + 1) << pos;
        } else {
            range = split + 1;
        }
        let shift = 7 ^ (31 - range.leading_zeros());
        range <<= shift;
        self.bits -= shift as i32;
        self.range = range - 1;
        bit
    }

    fn literal(&mut self, n: u32) -> u32 {
        let mut v = 0;
        for _ in 0..n {
            v = (v << 1) | u32::from(self.bit(128));
        }
        v
    }

    fn signed(&mut self, n: u32) -> i32 {
        let v = self.literal(n) as i32;
        if self.bit(128) {
            -v
        } else {
            v
        }
    }

    fn flag(&mut self) -> bool {
        self.bit(128)
    }
}

/// Header fields of a `VP8 ` chunk.
#[derive(Debug, Clone, Copy)]
pub(super) struct Header {
    pub width: u32,
    pub height: u32,
    first_partition: usize,
}

/// Reads the 10-byte key-frame header.
pub(super) fn header(data: &[u8]) -> Result<Header, ImageError> {
    if data.len() < 10 {
        return Err(ImageError::Truncated);
    }
    let tag = u32::from(data[0]) | (u32::from(data[1]) << 8) | (u32::from(data[2]) << 16);
    if tag & 1 != 0 {
        return Err(ImageError::Unsupported("VP8 inter frame"));
    }
    if (tag >> 1) & 7 > 3 {
        return Err(ImageError::BadHeader("VP8 profile"));
    }
    if (tag >> 4) & 1 == 0 {
        return Err(ImageError::BadHeader("VP8 frame not shown"));
    }
    if data[3..6] != [0x9d, 0x01, 0x2a] {
        return Err(ImageError::BadHeader("VP8 start code"));
    }
    let width = u32::from(u16::from_le_bytes([data[6], data[7]]) & 0x3fff);
    let height = u32::from(u16::from_le_bytes([data[8], data[9]]) & 0x3fff);
    if width == 0 || height == 0 {
        return Err(ImageError::BadHeader("dimensions"));
    }
    let first_partition = (tag >> 5) as usize;
    if first_partition > data.len() - 10 {
        return Err(ImageError::Truncated);
    }
    Ok(Header {
        width,
        height,
        first_partition,
    })
}

#[derive(Clone, Copy, Default)]
struct Quant {
    y1: [i32; 2],
    y2: [i32; 2],
    uv: [i32; 2],
}

#[derive(Clone, Copy, Default)]
struct FilterInfo {
    /// `2 * level + interior`, 0 = no filtering.
    limit: i32,
    interior: i32,
    hev: i32,
    inner: bool,
}

/// Per-macroblock data parsed from the first partition and the tokens.
#[derive(Clone, Copy)]
struct Macroblock {
    segment: usize,
    skip: bool,
    is_4x4: bool,
    /// 16x16 mode in `modes[0]`, else the sixteen 4x4 modes.
    modes: [u8; 16],
    uv_mode: u8,
}

/// Probabilities `[type][band][context][node]`.
type CoeffProbs = [[[[u8; 11]; 3]; 8]; 4];

struct Frame {
    mb_w: usize,
    width: usize,
    height: usize,
    /// Planes padded to whole macroblocks.
    y: Vec<u8>,
    u: Vec<u8>,
    v: Vec<u8>,
}

impl Frame {
    fn y_stride(&self) -> usize {
        self.mb_w * 16
    }
    fn uv_stride(&self) -> usize {
        self.mb_w * 8
    }
}

/// Decodes a `VP8 ` chunk payload into straight RGBA8 (alpha 255). The
/// dimensions were checked against the limits by the caller.
pub(super) fn decode_rgba(data: &[u8], hdr: Header) -> Result<Vec<u8>, ImageError> {
    let frame = decode_frame(data, hdr)?;
    Ok(yuv_to_rgba(&frame))
}

fn decode_frame(data: &[u8], hdr: Header) -> Result<Frame, ImageError> {
    let first = data
        .get(10..10 + hdr.first_partition)
        .ok_or(ImageError::Truncated)?;
    let rest = data
        .get(10 + hdr.first_partition..)
        .ok_or(ImageError::Truncated)?;
    let mut br = BoolDecoder::new(first);
    let _color_space = br.flag();
    let _clamping = br.flag();

    // Segmentation.
    let use_segment = br.flag();
    let mut update_map = false;
    let mut absolute = false;
    let mut seg_quant = [0i32; 4];
    let mut seg_filter = [0i32; 4];
    let mut seg_probs = [255u8; 3];
    if use_segment {
        update_map = br.flag();
        if br.flag() {
            absolute = br.flag();
            for q in &mut seg_quant {
                *q = if br.flag() { br.signed(7) } else { 0 };
            }
            for f in &mut seg_filter {
                *f = if br.flag() { br.signed(6) } else { 0 };
            }
        }
        if update_map {
            for p in &mut seg_probs {
                *p = if br.flag() { br.literal(8) as u8 } else { 255 };
            }
        }
    }

    // Loop filter.
    let simple = br.flag();
    let level = br.literal(6) as i32;
    let sharpness = br.literal(3) as i32;
    let use_lf_delta = br.flag();
    let mut ref_delta = [0i32; 4];
    let mut mode_delta = [0i32; 4];
    if use_lf_delta && br.flag() {
        for d in &mut ref_delta {
            if br.flag() {
                *d = br.signed(6);
            }
        }
        for d in &mut mode_delta {
            if br.flag() {
                *d = br.signed(6);
            }
        }
    }
    // 0 = off, 1 = simple, 2 = normal.
    let filter_type = if level == 0 {
        0
    } else if simple {
        1
    } else {
        2
    };

    // Token partitions.
    let num_parts = 1usize << br.literal(2);
    let sizes_len = 3 * (num_parts - 1);
    if rest.len() < sizes_len {
        return Err(ImageError::Truncated);
    }
    let mut parts: Vec<BoolDecoder<'_>> = Vec::with_capacity(num_parts);
    {
        let mut start = sizes_len;
        let mut left = rest.len() - sizes_len;
        for p in 0..num_parts - 1 {
            let s = &rest[3 * p..3 * p + 3];
            let size = (usize::from(s[0]) | (usize::from(s[1]) << 8) | (usize::from(s[2]) << 16))
                .min(left);
            parts.push(BoolDecoder::new(&rest[start..start + size]));
            start += size;
            left -= size;
        }
        if start >= rest.len() {
            return Err(ImageError::Truncated);
        }
        parts.push(BoolDecoder::new(&rest[start..]));
    }

    // Quantizers.
    let base_q = br.literal(7) as i32;
    let delta = |br: &mut BoolDecoder<'_>| if br.flag() { br.signed(4) } else { 0 };
    let dq_y1_dc = delta(&mut br);
    let dq_y2_dc = delta(&mut br);
    let dq_y2_ac = delta(&mut br);
    let dq_uv_dc = delta(&mut br);
    let dq_uv_ac = delta(&mut br);
    let mut quants = [Quant::default(); 4];
    for (s, quant) in quants.iter_mut().enumerate() {
        let q = if use_segment {
            seg_quant[s] + if absolute { 0 } else { base_q }
        } else {
            base_q
        };
        let at = |table: &[i32; 128], v: i32, max: i32| table[v.clamp(0, max) as usize];
        let mut y2_ac = (at(&AC_QUANT, q + dq_y2_ac, 127) * 101_581) >> 16;
        if y2_ac < 8 {
            y2_ac = 8;
        }
        *quant = Quant {
            y1: [at(&DC_QUANT, q + dq_y1_dc, 127), at(&AC_QUANT, q, 127)],
            y2: [at(&DC_QUANT, q + dq_y2_dc, 127) * 2, y2_ac],
            uv: [
                at(&DC_QUANT, q + dq_uv_dc, 117),
                at(&AC_QUANT, q + dq_uv_ac, 127),
            ],
        };
    }

    let _refresh_entropy = br.flag();
    let mut probs: CoeffProbs = DEFAULT_COEFF_PROBS;
    for (t, bands) in probs.iter_mut().enumerate() {
        for (b, contexts) in bands.iter_mut().enumerate() {
            for (c, nodes) in contexts.iter_mut().enumerate() {
                for (p, prob) in nodes.iter_mut().enumerate() {
                    if br.bit(COEFF_UPDATE_PROBS[t][b][c][p]) {
                        *prob = br.literal(8) as u8;
                    }
                }
            }
        }
    }
    let use_skip = br.flag();
    let skip_prob = if use_skip { br.literal(8) as u8 } else { 0 };

    // Filter strengths per segment and 4x4-ness (libwebp's precomputation).
    let mut strengths = [[FilterInfo::default(); 2]; 4];
    if filter_type > 0 {
        for (s, per) in strengths.iter_mut().enumerate() {
            let base = if use_segment {
                seg_filter[s] + if absolute { 0 } else { level }
            } else {
                level
            };
            for (i4x4, info) in per.iter_mut().enumerate() {
                let mut lvl = base;
                if use_lf_delta {
                    lvl += ref_delta[0];
                    if i4x4 == 1 {
                        lvl += mode_delta[0];
                    }
                }
                let lvl = lvl.clamp(0, 63);
                if lvl > 0 {
                    let mut ilevel = lvl;
                    if sharpness > 0 {
                        ilevel >>= if sharpness > 4 { 2 } else { 1 };
                        ilevel = ilevel.min(9 - sharpness);
                    }
                    let ilevel = ilevel.max(1);
                    *info = FilterInfo {
                        limit: 2 * lvl + ilevel,
                        interior: ilevel,
                        hev: if lvl >= 40 {
                            2
                        } else if lvl >= 15 {
                            1
                        } else {
                            0
                        },
                        inner: i4x4 == 1,
                    };
                } else {
                    *info = FilterInfo {
                        inner: i4x4 == 1,
                        ..FilterInfo::default()
                    };
                }
            }
        }
    }

    let width = hdr.width as usize;
    let height = hdr.height as usize;
    let mb_w = width.div_ceil(16);
    let mb_h = height.div_ceil(16);
    let mut frame = Frame {
        mb_w,
        width,
        height,
        y: vec![0; mb_w * 16 * mb_h * 16],
        u: vec![0; mb_w * 8 * mb_h * 8],
        v: vec![0; mb_w * 8 * mb_h * 8],
    };
    let mut filters = vec![FilterInfo::default(); mb_w * mb_h];

    // Contexts: 4x4 modes above (per column of subblocks) and to the left.
    let mut intra_top = vec![DC_PRED; mb_w * 4];
    // Non-zero flags above: bits 0-3 luma, 4-5 U, 6-7 V; plus Y2.
    let mut nz_top = vec![0u32; mb_w];
    let mut nz_dc_top = vec![0u32; mb_w];
    let mut row_mbs: Vec<Macroblock> = Vec::with_capacity(mb_w);
    let mut coeffs = [0i16; 384];

    for mb_y in 0..mb_h {
        // Modes of the whole row come first (first partition).
        row_mbs.clear();
        let mut intra_left = [DC_PRED; 4];
        for mb_x in 0..mb_w {
            let mb = parse_modes(
                &mut br,
                update_map,
                &seg_probs,
                use_skip,
                skip_prob,
                &mut intra_top[mb_x * 4..mb_x * 4 + 4],
                &mut intra_left,
            );
            row_mbs.push(mb);
        }
        if br.eof {
            return Err(ImageError::Truncated);
        }
        let tokens = &mut parts[mb_y & (num_parts - 1)];
        let mut nz_left = 0u32;
        let mut nz_dc_left = 0u32;
        for (mb_x, mb) in row_mbs.iter().enumerate() {
            let quant = &quants[mb.segment];
            let (non_zero_y, non_zero_uv) = if !mb.skip {
                coeffs.fill(0);
                parse_residuals(
                    tokens,
                    &probs,
                    quant,
                    mb.is_4x4,
                    &mut coeffs,
                    &mut nz_top[mb_x],
                    &mut nz_left,
                    &mut nz_dc_top[mb_x],
                    &mut nz_dc_left,
                )
            } else {
                nz_top[mb_x] = 0;
                nz_left = 0;
                if !mb.is_4x4 {
                    nz_dc_top[mb_x] = 0;
                    nz_dc_left = 0;
                }
                (0, 0)
            };
            if tokens.eof {
                return Err(ImageError::Truncated);
            }
            let skip = non_zero_y == 0 && non_zero_uv == 0;
            if filter_type > 0 {
                let mut info = strengths[mb.segment][usize::from(mb.is_4x4)];
                info.inner |= !skip;
                filters[mb_y * mb_w + mb_x] = info;
            }
            reconstruct(&mut frame, mb_x, mb_y, mb, &coeffs, non_zero_y, non_zero_uv);
        }
    }

    if filter_type > 0 {
        for mb_y in 0..mb_h {
            for mb_x in 0..mb_w {
                let info = filters[mb_y * mb_w + mb_x];
                loop_filter(&mut frame, mb_x, mb_y, info, filter_type == 1);
            }
        }
    }
    Ok(frame)
}

fn parse_modes(
    br: &mut BoolDecoder<'_>,
    update_map: bool,
    seg_probs: &[u8; 3],
    use_skip: bool,
    skip_prob: u8,
    top: &mut [u8],
    left: &mut [u8; 4],
) -> Macroblock {
    let segment = if update_map {
        if !br.bit(seg_probs[0]) {
            usize::from(br.bit(seg_probs[1]))
        } else {
            usize::from(br.bit(seg_probs[2])) + 2
        }
    } else {
        0
    };
    let skip = use_skip && br.bit(skip_prob);
    let is_4x4 = !br.bit(145);
    let mut modes = [DC_PRED; 16];
    if !is_4x4 {
        let ymode = if br.bit(156) {
            if br.bit(128) {
                TM_PRED
            } else {
                H_PRED
            }
        } else if br.bit(163) {
            V_PRED
        } else {
            DC_PRED
        };
        modes[0] = ymode;
        top.fill(ymode);
        left.fill(ymode);
    } else {
        for y in 0..4 {
            let mut ymode = left[y];
            for x in 0..4 {
                let prob = &KF_BMODE_PROBS[usize::from(top[x])][usize::from(ymode)];
                let mut i = 0usize;
                loop {
                    let next = BMODE_TREE[i + usize::from(br.bit(prob[i >> 1]))];
                    if next > 0 {
                        i = next as usize;
                    } else {
                        ymode = (-next) as u8;
                        break;
                    }
                }
                top[x] = ymode;
                modes[y * 4 + x] = ymode;
            }
            left[y] = ymode;
        }
    }
    let uv_mode = if !br.bit(142) {
        DC_PRED
    } else if !br.bit(114) {
        V_PRED
    } else if br.bit(183) {
        TM_PRED
    } else {
        H_PRED
    };
    Macroblock {
        segment,
        skip,
        is_4x4,
        modes,
        uv_mode,
    }
}

/// Reads one block's tokens from position `first`; returns the position
/// after the last non-zero coefficient (0 when the block is empty).
fn read_coeffs(
    br: &mut BoolDecoder<'_>,
    probs: &[[[u8; 11]; 3]; 8],
    ctx: usize,
    dq: [i32; 2],
    first: usize,
    out: &mut [i16],
) -> usize {
    let mut n = first;
    let mut p = &probs[BANDS[n]][ctx];
    while n < 16 {
        if !br.bit(p[0]) {
            return n;
        }
        while !br.bit(p[1]) {
            n += 1;
            if n == 16 {
                return 16;
            }
            p = &probs[BANDS[n]][0];
        }
        let next = &probs[BANDS[n + 1]];
        let v = if !br.bit(p[2]) {
            p = &next[1];
            1
        } else {
            let v = large_value(br, p);
            p = &next[2];
            v
        };
        let signed = if br.bit(128) { -v } else { v };
        // libwebp stores the product in 16 bits (only corrupt data overflows).
        out[ZIGZAG[n]] = (signed * dq[usize::from(n > 0)]) as i16;
        n += 1;
    }
    16
}

fn large_value(br: &mut BoolDecoder<'_>, p: &[u8; 11]) -> i32 {
    if !br.bit(p[3]) {
        if !br.bit(p[4]) {
            2
        } else {
            3 + i32::from(br.bit(p[5]))
        }
    } else if !br.bit(p[6]) {
        if !br.bit(p[7]) {
            5 + i32::from(br.bit(159))
        } else {
            7 + 2 * i32::from(br.bit(165)) + i32::from(br.bit(145))
        }
    } else {
        let bit1 = usize::from(br.bit(p[8]));
        let bit0 = usize::from(br.bit(p[9 + bit1]));
        let cat = 2 * bit1 + bit0;
        let mut v = 0i32;
        for &prob in CAT3456[cat] {
            v = 2 * v + i32::from(br.bit(prob));
        }
        v + 3 + (8 << cat)
    }
}

/// libwebp's 2-bit summary of a block: 0 empty, else non-zero.
#[inline]
fn nz_code(nz: usize, dc_nonzero: bool) -> u32 {
    if nz > 3 {
        3
    } else if nz > 1 {
        2
    } else {
        u32::from(dc_nonzero)
    }
}

/// Parses the coefficients of a macroblock into `coeffs` (16 Y, 4 U and
/// 4 V blocks of 16, dequantized, raster order); returns libwebp's
/// `non_zero_y` / `non_zero_uv` summaries.
#[allow(clippy::too_many_arguments)]
fn parse_residuals(
    br: &mut BoolDecoder<'_>,
    probs: &CoeffProbs,
    q: &Quant,
    is_4x4: bool,
    coeffs: &mut [i16; 384],
    top: &mut u32,
    left: &mut u32,
    top_dc: &mut u32,
    left_dc: &mut u32,
) -> (u32, u32) {
    let (first, ac_probs) = if !is_4x4 {
        let mut dc = [0i16; 16];
        let ctx = (*top_dc + *left_dc) as usize;
        let nz = read_coeffs(br, &probs[1], ctx, q.y2, 0, &mut dc);
        let flag = u32::from(nz > 0);
        *top_dc = flag;
        *left_dc = flag;
        inverse_wht(&dc, coeffs);
        (1, &probs[0])
    } else {
        (0, &probs[3])
    };

    let mut non_zero_y = 0u32;
    let mut tnz = *top & 0x0f;
    let mut lnz = *left & 0x0f;
    for y in 0..4 {
        let mut l = lnz & 1;
        let mut nz_coeffs = 0u32;
        for x in 0..4 {
            let ctx = (l + (tnz & 1)) as usize;
            let block = &mut coeffs[(y * 4 + x) * 16..(y * 4 + x) * 16 + 16];
            let nz = read_coeffs(br, ac_probs, ctx, q.y1, first, block);
            l = u32::from(nz > first);
            tnz = (tnz >> 1) | (l << 7);
            nz_coeffs = (nz_coeffs << 2) | nz_code(nz, block[0] != 0);
        }
        tnz >>= 4;
        lnz = (lnz >> 1) | (l << 7);
        non_zero_y = (non_zero_y << 8) | nz_coeffs;
    }
    let mut out_top = tnz;
    let mut out_left = lnz >> 4;

    let mut non_zero_uv = 0u32;
    for ch in [0u32, 2] {
        let mut nz_coeffs = 0u32;
        let mut tnz = *top >> (4 + ch);
        let mut lnz = *left >> (4 + ch);
        for y in 0..2 {
            let mut l = lnz & 1;
            for x in 0..2 {
                let ctx = (l + (tnz & 1)) as usize;
                let index = 16 + (ch as usize) * 2 + y * 2 + x;
                let block = &mut coeffs[index * 16..index * 16 + 16];
                let nz = read_coeffs(br, &probs[2], ctx, q.uv, 0, block);
                l = u32::from(nz > 0);
                tnz = (tnz >> 1) | (l << 3);
                nz_coeffs = (nz_coeffs << 2) | nz_code(nz, block[0] != 0);
            }
            tnz >>= 2;
            lnz = (lnz >> 1) | (l << 5);
        }
        non_zero_uv |= nz_coeffs << (4 * ch);
        out_top |= (tnz << 4) << ch;
        out_left |= (lnz & 0xf0) << ch;
    }
    *top = out_top;
    *left = out_left;
    (non_zero_y, non_zero_uv)
}

/// Inverse Walsh-Hadamard transform of the Y2 block into the DC of the 16
/// luma blocks.
fn inverse_wht(input: &[i16; 16], coeffs: &mut [i16; 384]) {
    let mut tmp = [0i32; 16];
    for i in 0..4 {
        let a0 = i32::from(input[i]) + i32::from(input[12 + i]);
        let a1 = i32::from(input[4 + i]) + i32::from(input[8 + i]);
        let a2 = i32::from(input[4 + i]) - i32::from(input[8 + i]);
        let a3 = i32::from(input[i]) - i32::from(input[12 + i]);
        tmp[i] = a0 + a1;
        tmp[8 + i] = a0 - a1;
        tmp[4 + i] = a3 + a2;
        tmp[12 + i] = a3 - a2;
    }
    for i in 0..4 {
        let dc = tmp[i * 4] + 3;
        let a0 = dc + tmp[3 + i * 4];
        let a1 = tmp[1 + i * 4] + tmp[2 + i * 4];
        let a2 = tmp[1 + i * 4] - tmp[2 + i * 4];
        let a3 = dc - tmp[3 + i * 4];
        let base = i * 64;
        coeffs[base] = ((a0 + a1) >> 3) as i16;
        coeffs[base + 16] = ((a3 + a2) >> 3) as i16;
        coeffs[base + 32] = ((a0 - a1) >> 3) as i16;
        coeffs[base + 48] = ((a3 - a2) >> 3) as i16;
    }
}

// The second pass of the inverse DCT sees sums of four dequantized
// coefficients (up to about 2^17), so the products below can leave `i32` on a
// corrupt or hostile stream. libwebp does the same arithmetic in C `int`,
// which wraps in practice; wrapping keeps our output bit-identical to it and
// never panics (found by cargo-fuzz).
#[inline]
fn mul1(a: i32) -> i32 {
    (a.wrapping_mul(20_091) >> 16).wrapping_add(a)
}

#[inline]
fn mul2(a: i32) -> i32 {
    a.wrapping_mul(35_468) >> 16
}

#[inline]
fn clip8(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

/// Adds the inverse DCT of `input` to the 4x4 block at `dst[at]`.
fn inverse_dct_add(input: &[i16], dst: &mut [u8], at: usize, stride: usize) {
    let mut c = [0i32; 16];
    for i in 0..4 {
        let i0 = i32::from(input[i]);
        let i4 = i32::from(input[4 + i]);
        let i8 = i32::from(input[8 + i]);
        let i12 = i32::from(input[12 + i]);
        let a = i0 + i8;
        let b = i0 - i8;
        let cc = mul2(i4) - mul1(i12);
        let d = mul1(i4) + mul2(i12);
        c[i * 4] = a + d;
        c[i * 4 + 1] = b + cc;
        c[i * 4 + 2] = b - cc;
        c[i * 4 + 3] = a - d;
    }
    for i in 0..4 {
        let dc = c[i] + 4;
        let a = dc + c[8 + i];
        let b = dc - c[8 + i];
        let cc = mul2(c[4 + i]) - mul1(c[12 + i]);
        let d = mul1(c[4 + i]) + mul2(c[12 + i]);
        let row = at + i * stride;
        let px = &mut dst[row..row + 4];
        px[0] = clip8(i32::from(px[0]) + ((a + d) >> 3));
        px[1] = clip8(i32::from(px[1]) + ((b + cc) >> 3));
        px[2] = clip8(i32::from(px[2]) + ((b - cc) >> 3));
        px[3] = clip8(i32::from(px[3]) + ((a - d) >> 3));
    }
}

/// Work area of one macroblock plane: row 0 is the row above, column 0 the
/// column to the left; luma has 4 extra columns for the top-right samples.
const WS: usize = 21;

#[inline]
fn avg3(a: u8, b: u8, c: u8) -> u8 {
    ((u32::from(a) + 2 * u32::from(b) + u32::from(c) + 2) >> 2) as u8
}

#[inline]
fn avg2(a: u8, b: u8) -> u8 {
    ((u32::from(a) + u32::from(b) + 1) >> 1) as u8
}

/// Fills the borders of a `size`-sample work area like libwebp:
/// 127 above the first row, 129 left of the first column, 129 (or 127 on
/// the first row) top-left.
fn load_context(ws: &mut [u8], plane: &[u8], stride: usize, size: usize, mb_x: usize, mb_y: usize) {
    let x0 = mb_x * size;
    let y0 = mb_y * size;
    if mb_y == 0 {
        ws[..=size].fill(127);
    } else {
        let above = (y0 - 1) * stride;
        ws[1..=size].copy_from_slice(&plane[above + x0..above + x0 + size]);
        ws[0] = if mb_x == 0 {
            129
        } else {
            plane[above + x0 - 1]
        };
    }
    for j in 0..size {
        ws[(j + 1) * WS] = if mb_x == 0 {
            129
        } else {
            plane[(y0 + j) * stride + x0 - 1]
        };
    }
}

fn reconstruct(
    frame: &mut Frame,
    mb_x: usize,
    mb_y: usize,
    mb: &Macroblock,
    coeffs: &[i16; 384],
    non_zero_y: u32,
    non_zero_uv: u32,
) {
    let mut ws = [0u8; WS * 17];
    let y_stride = frame.y_stride();
    load_context(&mut ws, &frame.y, y_stride, 16, mb_x, mb_y);
    if mb.is_4x4 {
        // Top-right samples: from the next macroblock above, the last one
        // repeated on the right edge, 127 on the first row; the same four
        // serve the right column's lower subblocks.
        let mut tr = [127u8; 4];
        if mb_y > 0 {
            let above = (mb_y * 16 - 1) * y_stride + mb_x * 16;
            if mb_x + 1 < frame.mb_w {
                tr.copy_from_slice(&frame.y[above + 16..above + 20]);
            } else {
                tr = [frame.y[above + 15]; 4];
            }
        }
        for r in [0usize, 4, 8, 12] {
            ws[r * WS + 17..r * WS + 21].copy_from_slice(&tr);
        }
        for n in 0..16 {
            let (bx, by) = (n % 4, n / 4);
            let at = (by * 4 + 1) * WS + bx * 4 + 1;
            predict_4x4(&mut ws, at, mb.modes[n]);
            if (non_zero_y << (2 * n)) >> 30 != 0 {
                inverse_dct_add(&coeffs[n * 16..n * 16 + 16], &mut ws, at, WS);
            }
        }
    } else {
        let mode = check_mode(mb_x, mb_y, mb.modes[0]);
        predict_block(&mut ws, 16, mode);
        if non_zero_y != 0 {
            for n in 0..16 {
                if (non_zero_y << (2 * n)) >> 30 != 0 {
                    let at = ((n / 4) * 4 + 1) * WS + (n % 4) * 4 + 1;
                    inverse_dct_add(&coeffs[n * 16..n * 16 + 16], &mut ws, at, WS);
                }
            }
        }
    }
    for j in 0..16 {
        let dst = (mb_y * 16 + j) * y_stride + mb_x * 16;
        frame.y[dst..dst + 16].copy_from_slice(&ws[(j + 1) * WS + 1..(j + 1) * WS + 17]);
    }

    let uv_stride = frame.uv_stride();
    let uv_mode = check_mode(mb_x, mb_y, mb.uv_mode);
    for (plane, base, bits) in [
        (&mut frame.u, 16usize, non_zero_uv & 0xff),
        (&mut frame.v, 20usize, (non_zero_uv >> 8) & 0xff),
    ] {
        let mut ws = [0u8; WS * 9];
        load_context(&mut ws, plane, uv_stride, 8, mb_x, mb_y);
        predict_block(&mut ws, 8, uv_mode);
        if bits != 0 {
            for n in 0..4 {
                let at = ((n / 2) * 4 + 1) * WS + (n % 2) * 4 + 1;
                let block = &coeffs[(base + n) * 16..(base + n) * 16 + 16];
                inverse_dct_add(block, &mut ws, at, WS);
            }
        }
        for j in 0..8 {
            let dst = (mb_y * 8 + j) * uv_stride + mb_x * 8;
            plane[dst..dst + 8].copy_from_slice(&ws[(j + 1) * WS + 1..(j + 1) * WS + 9]);
        }
    }
}

/// DC prediction variants at the frame edges (libwebp's `CheckMode`).
const DC_NO_TOP: u8 = 10;
const DC_NO_LEFT: u8 = 11;
const DC_NO_TOP_LEFT: u8 = 12;

fn check_mode(mb_x: usize, mb_y: usize, mode: u8) -> u8 {
    if mode != DC_PRED {
        return mode;
    }
    match (mb_x == 0, mb_y == 0) {
        (true, true) => DC_NO_TOP_LEFT,
        (true, false) => DC_NO_LEFT,
        (false, true) => DC_NO_TOP,
        (false, false) => DC_PRED,
    }
}

/// 16x16 luma or 8x8 chroma prediction into the work area.
fn predict_block(ws: &mut [u8], size: usize, mode: u8) {
    let shift = if size == 16 { 4 } else { 3 };
    let top_sum = || ws[1..=size].iter().map(|&v| u32::from(v)).sum::<u32>();
    let left_sum = || (1..=size).map(|j| u32::from(ws[j * WS])).sum::<u32>();
    let fill = |ws: &mut [u8], v: u8| {
        for j in 1..=size {
            ws[j * WS + 1..j * WS + 1 + size].fill(v);
        }
    };
    match mode {
        DC_PRED => {
            let v = (top_sum() + left_sum() + (1 << shift)) >> (shift + 1);
            fill(ws, v as u8);
        }
        DC_NO_TOP => {
            let v = (left_sum() + (1 << (shift - 1))) >> shift;
            fill(ws, v as u8);
        }
        DC_NO_LEFT => {
            let v = (top_sum() + (1 << (shift - 1))) >> shift;
            fill(ws, v as u8);
        }
        DC_NO_TOP_LEFT => fill(ws, 0x80),
        V_PRED => {
            for j in 1..=size {
                ws.copy_within(1..=size, j * WS + 1);
            }
        }
        H_PRED => {
            for j in 1..=size {
                let v = ws[j * WS];
                ws[j * WS + 1..j * WS + 1 + size].fill(v);
            }
        }
        _ => true_motion(ws, WS + 1, size),
    }
}

/// TM prediction of a `size` block at `at`: `left + top - top_left`.
fn true_motion(ws: &mut [u8], at: usize, size: usize) {
    let tl = i32::from(ws[at - WS - 1]);
    for j in 0..size {
        let left = i32::from(ws[at + j * WS - 1]);
        for i in 0..size {
            let top = i32::from(ws[at - WS + i]);
            ws[at + j * WS + i] = clip8(left + top - tl);
        }
    }
}

/// 4x4 luma prediction of the subblock at `at` (libwebp's `dec.c`).
fn predict_4x4(ws: &mut [u8], at: usize, mode: u8) {
    let top = |i: usize| ws[at - WS + i];
    let (a, b, c, d) = (top(0), top(1), top(2), top(3));
    let (e, f, g, h) = (top(4), top(5), top(6), top(7));
    let x = ws[at - WS - 1];
    let (i, j, k, l) = (
        ws[at - 1],
        ws[at + WS - 1],
        ws[at + 2 * WS - 1],
        ws[at + 3 * WS - 1],
    );
    let mut out = [[0u8; 4]; 4]; // out[row][col]
    match mode {
        DC_PRED => {
            let sum: u32 = [a, b, c, d, i, j, k, l].iter().map(|&v| u32::from(v)).sum();
            out = [[((sum + 4) >> 3) as u8; 4]; 4];
        }
        TM_PRED => {
            true_motion(ws, at, 4);
            return;
        }
        V_PRED => {
            let row = [avg3(x, a, b), avg3(a, b, c), avg3(b, c, d), avg3(c, d, e)];
            out = [row; 4];
        }
        H_PRED => {
            out = [
                [avg3(x, i, j); 4],
                [avg3(i, j, k); 4],
                [avg3(j, k, l); 4],
                [avg3(k, l, l); 4],
            ];
        }
        B_RD_PRED => {
            out[3][0] = avg3(j, k, l);
            let v = avg3(i, j, k);
            out[3][1] = v;
            out[2][0] = v;
            let v = avg3(x, i, j);
            out[3][2] = v;
            out[2][1] = v;
            out[1][0] = v;
            let v = avg3(a, x, i);
            out[3][3] = v;
            out[2][2] = v;
            out[1][1] = v;
            out[0][0] = v;
            let v = avg3(b, a, x);
            out[2][3] = v;
            out[1][2] = v;
            out[0][1] = v;
            let v = avg3(c, b, a);
            out[1][3] = v;
            out[0][2] = v;
            out[0][3] = avg3(d, c, b);
        }
        B_LD_PRED => {
            out[0][0] = avg3(a, b, c);
            let v = avg3(b, c, d);
            out[0][1] = v;
            out[1][0] = v;
            let v = avg3(c, d, e);
            out[0][2] = v;
            out[1][1] = v;
            out[2][0] = v;
            let v = avg3(d, e, f);
            out[0][3] = v;
            out[1][2] = v;
            out[2][1] = v;
            out[3][0] = v;
            let v = avg3(e, f, g);
            out[1][3] = v;
            out[2][2] = v;
            out[3][1] = v;
            let v = avg3(f, g, h);
            out[2][3] = v;
            out[3][2] = v;
            out[3][3] = avg3(g, h, h);
        }
        B_VR_PRED => {
            let v = avg2(x, a);
            out[0][0] = v;
            out[2][1] = v;
            let v = avg2(a, b);
            out[0][1] = v;
            out[2][2] = v;
            let v = avg2(b, c);
            out[0][2] = v;
            out[2][3] = v;
            out[0][3] = avg2(c, d);
            out[3][0] = avg3(k, j, i);
            out[2][0] = avg3(j, i, x);
            let v = avg3(i, x, a);
            out[1][0] = v;
            out[3][1] = v;
            let v = avg3(x, a, b);
            out[1][1] = v;
            out[3][2] = v;
            let v = avg3(a, b, c);
            out[1][2] = v;
            out[3][3] = v;
            out[1][3] = avg3(b, c, d);
        }
        B_VL_PRED => {
            out[0][0] = avg2(a, b);
            let v = avg2(b, c);
            out[0][1] = v;
            out[2][0] = v;
            let v = avg2(c, d);
            out[0][2] = v;
            out[2][1] = v;
            let v = avg2(d, e);
            out[0][3] = v;
            out[2][2] = v;
            out[1][0] = avg3(a, b, c);
            let v = avg3(b, c, d);
            out[1][1] = v;
            out[3][0] = v;
            let v = avg3(c, d, e);
            out[1][2] = v;
            out[3][1] = v;
            let v = avg3(d, e, f);
            out[1][3] = v;
            out[3][2] = v;
            out[2][3] = avg3(e, f, g);
            out[3][3] = avg3(f, g, h);
        }
        B_HU_PRED => {
            out[0][0] = avg2(i, j);
            let v = avg2(j, k);
            out[0][2] = v;
            out[1][0] = v;
            let v = avg2(k, l);
            out[1][2] = v;
            out[2][0] = v;
            out[0][1] = avg3(i, j, k);
            let v = avg3(j, k, l);
            out[0][3] = v;
            out[1][1] = v;
            let v = avg3(k, l, l);
            out[1][3] = v;
            out[2][1] = v;
            out[2][3] = l;
            out[2][2] = l;
            out[3] = [l; 4];
        }
        _ => {
            // B_HD_PRED
            let v = avg2(i, x);
            out[0][0] = v;
            out[1][2] = v;
            let v = avg2(j, i);
            out[1][0] = v;
            out[2][2] = v;
            let v = avg2(k, j);
            out[2][0] = v;
            out[3][2] = v;
            out[3][0] = avg2(l, k);
            out[0][3] = avg3(a, b, c);
            out[0][2] = avg3(x, a, b);
            let v = avg3(i, x, a);
            out[0][1] = v;
            out[1][3] = v;
            let v = avg3(j, i, x);
            out[1][1] = v;
            out[2][3] = v;
            let v = avg3(k, j, i);
            out[2][1] = v;
            out[3][3] = v;
            out[3][1] = avg3(l, k, j);
        }
    }
    for (r, row) in out.iter().enumerate() {
        ws[at + r * WS..at + r * WS + 4].copy_from_slice(row);
    }
}

// ---- Loop filter (RFC 6386 section 15, libwebp's dsp/dec.c) ----

#[inline]
fn sclip1(v: i32) -> i32 {
    v.clamp(-128, 127)
}

#[inline]
fn sclip2(v: i32) -> i32 {
    v.clamp(-16, 15)
}

/// Pixel accessor: `p[at + k * step]`.
#[inline]
fn px(p: &[u8], at: usize, step: isize, k: isize) -> i32 {
    i32::from(p[(at as isize + k * step) as usize])
}

#[inline]
fn set(p: &mut [u8], at: usize, step: isize, k: isize, v: i32) {
    p[(at as isize + k * step) as usize] = clip8(v);
}

fn filter2(p: &mut [u8], at: usize, step: isize) {
    let (p1, p0, q0, q1) = (
        px(p, at, step, -2),
        px(p, at, step, -1),
        px(p, at, step, 0),
        px(p, at, step, 1),
    );
    let a = 3 * (q0 - p0) + sclip1(p1 - q1);
    let a1 = sclip2((a + 4) >> 3);
    let a2 = sclip2((a + 3) >> 3);
    set(p, at, step, -1, p0 + a2);
    set(p, at, step, 0, q0 - a1);
}

fn filter4(p: &mut [u8], at: usize, step: isize) {
    let (p1, p0, q0, q1) = (
        px(p, at, step, -2),
        px(p, at, step, -1),
        px(p, at, step, 0),
        px(p, at, step, 1),
    );
    let a = 3 * (q0 - p0);
    let a1 = sclip2((a + 4) >> 3);
    let a2 = sclip2((a + 3) >> 3);
    let a3 = (a1 + 1) >> 1;
    set(p, at, step, -2, p1 + a3);
    set(p, at, step, -1, p0 + a2);
    set(p, at, step, 0, q0 - a1);
    set(p, at, step, 1, q1 - a3);
}

fn filter6(p: &mut [u8], at: usize, step: isize) {
    let p2 = px(p, at, step, -3);
    let (p1, p0, q0, q1) = (
        px(p, at, step, -2),
        px(p, at, step, -1),
        px(p, at, step, 0),
        px(p, at, step, 1),
    );
    let q2 = px(p, at, step, 2);
    let a = sclip1(3 * (q0 - p0) + sclip1(p1 - q1));
    let a1 = (27 * a + 63) >> 7;
    let a2 = (18 * a + 63) >> 7;
    let a3 = (9 * a + 63) >> 7;
    set(p, at, step, -3, p2 + a3);
    set(p, at, step, -2, p1 + a2);
    set(p, at, step, -1, p0 + a1);
    set(p, at, step, 0, q0 - a1);
    set(p, at, step, 1, q1 - a2);
    set(p, at, step, 2, q2 - a3);
}

#[inline]
fn hev(p: &[u8], at: usize, step: isize, thresh: i32) -> bool {
    (px(p, at, step, -2) - px(p, at, step, -1)).abs() > thresh
        || (px(p, at, step, 1) - px(p, at, step, 0)).abs() > thresh
}

#[inline]
fn needs_filter(p: &[u8], at: usize, step: isize, t: i32) -> bool {
    let (p1, p0, q0, q1) = (
        px(p, at, step, -2),
        px(p, at, step, -1),
        px(p, at, step, 0),
        px(p, at, step, 1),
    );
    4 * (p0 - q0).abs() + (p1 - q1).abs() <= t
}

#[inline]
fn needs_filter2(p: &[u8], at: usize, step: isize, t: i32, it: i32) -> bool {
    let v = |k| px(p, at, step, k);
    let (p3, p2, p1, p0, q0, q1, q2, q3) = (v(-4), v(-3), v(-2), v(-1), v(0), v(1), v(2), v(3));
    if 4 * (p0 - q0).abs() + (p1 - q1).abs() > t {
        return false;
    }
    (p3 - p2).abs() <= it
        && (p2 - p1).abs() <= it
        && (p1 - p0).abs() <= it
        && (q3 - q2).abs() <= it
        && (q2 - q1).abs() <= it
        && (q1 - q0).abs() <= it
}

/// Simple filter across one edge of `len` pixels: `step` crosses the
/// edge, `along` walks it.
fn simple_edge(p: &mut [u8], at: usize, step: isize, along: usize, len: usize, thresh: i32) {
    let t = 2 * thresh + 1;
    for n in 0..len {
        let a = at + n * along;
        if needs_filter(p, a, step, t) {
            filter2(p, a, step);
        }
    }
}

/// Normal filter across one edge; `mb_edge` uses the 6-tap filter.
#[allow(clippy::too_many_arguments)]
fn normal_edge(
    p: &mut [u8],
    at: usize,
    step: isize,
    along: usize,
    len: usize,
    thresh: i32,
    ithresh: i32,
    hev_thresh: i32,
    mb_edge: bool,
) {
    let t = 2 * thresh + 1;
    for n in 0..len {
        let a = at + n * along;
        if needs_filter2(p, a, step, t, ithresh) {
            if hev(p, a, step, hev_thresh) {
                filter2(p, a, step);
            } else if mb_edge {
                filter6(p, a, step);
            } else {
                filter4(p, a, step);
            }
        }
    }
}

fn loop_filter(frame: &mut Frame, mb_x: usize, mb_y: usize, f: FilterInfo, simple: bool) {
    if f.limit == 0 {
        return;
    }
    let ys = frame.y_stride();
    let y_at = mb_y * 16 * ys + mb_x * 16;
    let limit = f.limit;
    if simple {
        let y = &mut frame.y;
        if mb_x > 0 {
            simple_edge(y, y_at, 1, ys, 16, limit + 4);
        }
        if f.inner {
            for k in 1..4 {
                simple_edge(y, y_at + 4 * k, 1, ys, 16, limit);
            }
        }
        if mb_y > 0 {
            simple_edge(y, y_at, ys as isize, 1, 16, limit + 4);
        }
        if f.inner {
            for k in 1..4 {
                simple_edge(y, y_at + 4 * k * ys, ys as isize, 1, 16, limit);
            }
        }
        return;
    }
    let uvs = frame.uv_stride();
    let uv_at = mb_y * 8 * uvs + mb_x * 8;
    let (il, hv) = (f.interior, f.hev);
    let Frame { y, u, v, .. } = frame;
    if mb_x > 0 {
        normal_edge(y, y_at, 1, ys, 16, limit + 4, il, hv, true);
        normal_edge(u, uv_at, 1, uvs, 8, limit + 4, il, hv, true);
        normal_edge(v, uv_at, 1, uvs, 8, limit + 4, il, hv, true);
    }
    if f.inner {
        for k in 1..4 {
            normal_edge(y, y_at + 4 * k, 1, ys, 16, limit, il, hv, false);
        }
        normal_edge(u, uv_at + 4, 1, uvs, 8, limit, il, hv, false);
        normal_edge(v, uv_at + 4, 1, uvs, 8, limit, il, hv, false);
    }
    if mb_y > 0 {
        normal_edge(y, y_at, ys as isize, 1, 16, limit + 4, il, hv, true);
        normal_edge(u, uv_at, uvs as isize, 1, 8, limit + 4, il, hv, true);
        normal_edge(v, uv_at, uvs as isize, 1, 8, limit + 4, il, hv, true);
    }
    if f.inner {
        for k in 1..4 {
            normal_edge(
                y,
                y_at + 4 * k * ys,
                ys as isize,
                1,
                16,
                limit,
                il,
                hv,
                false,
            );
        }
        normal_edge(u, uv_at + 4 * uvs, uvs as isize, 1, 8, limit, il, hv, false);
        normal_edge(v, uv_at + 4 * uvs, uvs as isize, 1, 8, limit, il, hv, false);
    }
}

// ---- YUV 4:2:0 to RGB (libwebp's yuv.h and fancy upsampler) ----

#[inline]
fn mult_hi(v: i32, coeff: i32) -> i32 {
    (v * coeff) >> 8
}

#[inline]
fn yuv_clip(v: i32) -> u8 {
    if v & !((256 << 6) - 1) == 0 {
        (v >> 6) as u8
    } else if v < 0 {
        0
    } else {
        255
    }
}

#[inline]
fn yuv_to_rgb(y: u8, u: u8, v: u8) -> [u8; 3] {
    let (y, u, v) = (i32::from(y), i32::from(u), i32::from(v));
    let luma = mult_hi(y, 19_077);
    [
        yuv_clip(luma + mult_hi(v, 26_149) - 14_234),
        yuv_clip(luma - mult_hi(u, 6_419) - mult_hi(v, 13_320) + 8_708),
        yuv_clip(luma + mult_hi(u, 33_050) - 17_685),
    ]
}

/// One output row: luma row `y` with the chroma rows `near` (weight 3) and
/// `far` (weight 1), upsampled horizontally with the same 9-3-3-1 kernel.
fn upsample_row(frame: &Frame, y: usize, near: usize, far: usize, out: &mut [u8]) {
    let w = frame.width;
    let ys = frame.y_stride();
    let uvs = frame.uv_stride();
    let luma = &frame.y[y * ys..y * ys + w];
    let chroma = |plane: &[u8], x: usize| -> (u32, u32) {
        (
            u32::from(plane[near * uvs + x]),
            u32::from(plane[far * uvs + x]),
        )
    };
    // Vertical blend at chroma column x: 3 * near + far (scaled by 4).
    let column = |x: usize| -> (u32, u32) {
        let (un, uf) = chroma(&frame.u, x);
        let (vn, vf) = chroma(&frame.v, x);
        (3 * un + uf, 3 * vn + vf)
    };
    let put = |out: &mut [u8], x: usize, u: u32, v: u32| {
        let rgb = yuv_to_rgb(luma[x], u as u8, v as u8);
        out[x * 4..x * 4 + 3].copy_from_slice(&rgb);
        out[x * 4 + 3] = 255;
    };
    // libwebp works on (u | v << 16) pairs; the lanes never interact, so
    // the per-channel form below gives the same values.
    let (mut l_u, mut l_v) = column(0);
    // First pixel: (3 * near + far + 2) / 4.
    put(out, 0, (l_u + 2) >> 2, (l_v + 2) >> 2);
    let last_pair = (w - 1) >> 1;
    for x in 1..=last_pair {
        let (c_u, c_v) = column(x);
        // (9 * a + 3 * b + 3 * c + d) / 16 for the two pixels between
        // chroma columns x - 1 and x (the columns are already 3 * near + far).
        let pair = |l: u32, c: u32| -> (u32, u32) { ((3 * l + c + 8) >> 4, (l + 3 * c + 8) >> 4) };
        let (u0, u1) = pair(l_u, c_u);
        let (v0, v1) = pair(l_v, c_v);
        put(out, 2 * x - 1, u0, v0);
        put(out, 2 * x, u1, v1);
        l_u = c_u;
        l_v = c_v;
    }
    if w & 1 == 0 {
        put(out, w - 1, (l_u + 2) >> 2, (l_v + 2) >> 2);
    }
}

fn yuv_to_rgba(frame: &Frame) -> Vec<u8> {
    let (w, h) = (frame.width, frame.height);
    let mut out = vec![0u8; w * h * 4];
    let uv_h = h.div_ceil(2);
    for (y, row) in out.chunks_exact_mut(w * 4).enumerate() {
        // Row 0 and the last row of an even height use one chroma row;
        // others blend the two nearest (the nearer with weight 3).
        let (near, far) = if y == 0 {
            (0, 0)
        } else if y & 1 == 1 {
            let top = (y - 1) / 2;
            (top, (top + 1).min(uv_h - 1))
        } else {
            (y / 2, y / 2 - 1)
        };
        upsample_row(frame, y, near, far, row);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::inverse_dct_add;

    /// Extreme coefficients from a corrupt stream overflowed `i32` in the
    /// second pass (cargo-fuzz). They must decode without a panic.
    #[test]
    fn inverse_dct_survives_extreme_coefficients() {
        for value in [i16::MAX, i16::MIN] {
            let input = [value; 16];
            let mut dst = [128u8; 16];
            inverse_dct_add(&input, &mut dst, 0, 4);
            let mut mixed = [value; 16];
            for (i, c) in mixed.iter_mut().enumerate() {
                if i % 3 == 0 {
                    *c = value.wrapping_neg();
                }
            }
            inverse_dct_add(&mixed, &mut dst, 0, 4);
        }
    }
}
