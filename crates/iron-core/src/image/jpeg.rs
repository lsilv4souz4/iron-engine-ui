//! JPEG decoding (feature `image-png`, the in-house decoders): baseline and
//! progressive DCT, 8-bit, Huffman coded; grayscale, YCbCr and Adobe RGB;
//! any chroma subsampling up to 4x4; restart intervals. Not supported:
//! arithmetic coding, lossless and hierarchical modes, 12-bit samples and
//! CMYK (these return [`ImageError::Unsupported`]).
//!
//! Every length comes from the file and is checked before use; malformed
//! input returns an error, never panics. [`DecodeLimits`] is applied to the
//! frame header before any pixel buffer is allocated.
//!
//! Chroma is upsampled with a centered bilinear filter (the "fancy
//! upsampling" of libjpeg), so smooth color edges stay smooth.

use super::{DecodeLimits, ImageError, RgbaImage};

/// `true` when `bytes` starts with the JPEG SOI marker.
pub fn is_jpeg(bytes: &[u8]) -> bool {
    bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF
}

/// Zigzag index to natural (row-major) index.
const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// Bits looked up at once by the fast Huffman path.
const FAST_BITS: u32 = 9;

/// Most scans a file may have. A progressive file needs about ten; each scan
/// walks every block of the frame, so without a cap a small file of empty
/// scans could keep the CPU busy for a minute (libjpeg-turbo caps them too).
const MAX_SCANS: u32 = 1000;

/// DC predictions stay in this range. Real 8-bit and 12-bit files never get
/// near it; a hostile file adding the largest difference to every block would
/// otherwise overflow `i32`.
const DC_LIMIT: i32 = 1 << 20;

#[derive(Clone)]
struct Huffman {
    /// `(length << 8) | value` for codes up to `FAST_BITS` long, 0 = slow path.
    fast: Vec<u16>,
    /// Largest code of each length (-1: none), lengths 1..=16.
    maxcode: [i32; 18],
    /// `values` index minus the first code of each length.
    delta: [i32; 17],
    values: Vec<u8>,
}

impl Huffman {
    fn new(counts: &[u8; 16], values: Vec<u8>) -> Result<Self, ImageError> {
        let total: usize = counts.iter().map(|c| usize::from(*c)).sum();
        if total != values.len() || total > 256 {
            return Err(ImageError::BadData("huffman table"));
        }
        let mut fast = vec![0u16; 1 << FAST_BITS];
        let mut maxcode = [-1i32; 18];
        let mut delta = [0i32; 17];
        let mut code: i32 = 0;
        let mut k: usize = 0;
        for len in 1..=16usize {
            let n = usize::from(counts[len - 1]);
            delta[len] = k as i32 - code;
            // The codes of `len` bits must fit in `len` bits.
            if code + n as i32 > (1 << len) {
                return Err(ImageError::BadData("huffman code overflow"));
            }
            if n > 0 {
                for i in 0..n {
                    if len as u32 <= FAST_BITS {
                        // Every FAST_BITS-bit pattern starting with this code.
                        let shift = FAST_BITS - len as u32;
                        let first = (code as usize + i) << shift;
                        let entry = ((len as u16) << 8) | u16::from(values[k + i]);
                        for slot in fast.iter_mut().skip(first).take(1 << shift) {
                            *slot = entry;
                        }
                    }
                }
                code += n as i32;
                k += n;
                maxcode[len] = code - 1;
            }
            code <<= 1;
        }
        maxcode[17] = i32::MAX;
        Ok(Self {
            fast,
            maxcode,
            delta,
            values,
        })
    }
}

/// Reads the entropy-coded bits, removing the `FF 00` stuffing and stopping
/// at markers (then it feeds zeros).
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    acc: u64,
    count: u32,
    /// A marker was met: no more data until `reset`.
    marker: Option<u8>,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        Self {
            data,
            pos,
            acc: 0,
            count: 0,
            marker: None,
        }
    }

    fn fill(&mut self) {
        while self.count <= 56 {
            let mut byte = 0u8;
            if self.marker.is_none() {
                match self.data.get(self.pos) {
                    Some(&0xFF) => match self.data.get(self.pos + 1) {
                        Some(&0x00) => {
                            byte = 0xFF;
                            self.pos += 2;
                        }
                        Some(&m) => self.marker = Some(m),
                        None => self.marker = Some(0xD9),
                    },
                    Some(&b) => {
                        byte = b;
                        self.pos += 1;
                    }
                    None => self.marker = Some(0xD9),
                }
            }
            self.acc |= u64::from(byte) << (56 - self.count);
            self.count += 8;
        }
    }

    fn peek(&mut self, n: u32) -> u32 {
        if self.count < n {
            self.fill();
        }
        (self.acc >> (64 - n)) as u32
    }

    fn skip(&mut self, n: u32) {
        self.acc <<= n;
        self.count -= n;
    }

    fn bits(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        let v = self.peek(n);
        self.skip(n);
        v
    }

    fn bit(&mut self) -> bool {
        self.bits(1) == 1
    }

    /// `n` bits as a signed JPEG value (the EXTEND procedure).
    fn receive_extend(&mut self, n: u32) -> i32 {
        if n == 0 {
            return 0;
        }
        if n > 16 {
            return 0;
        }
        let v = self.bits(n) as i32;
        if v < (1 << (n - 1)) {
            v - (1 << n) + 1
        } else {
            v
        }
    }

    fn decode(&mut self, h: &Huffman) -> Result<u8, ImageError> {
        let look = self.peek(FAST_BITS) as usize;
        let entry = h.fast.get(look).copied().unwrap_or(0);
        if entry != 0 {
            self.skip(u32::from(entry >> 8));
            return Ok(entry as u8);
        }
        let all = self.peek(16) as i32;
        for len in (FAST_BITS as usize + 1)..=16 {
            let code = all >> (16 - len);
            if code <= h.maxcode[len] {
                self.skip(len as u32);
                let i = (code + h.delta[len]) as usize;
                return h
                    .values
                    .get(i)
                    .copied()
                    .ok_or(ImageError::BadData("huffman code"));
            }
        }
        Err(ImageError::BadData("huffman code"))
    }

    /// Drops the partial byte and consumes the expected restart marker.
    fn restart(&mut self) -> Result<(), ImageError> {
        self.acc = 0;
        self.count = 0;
        match self.marker.take() {
            Some(m @ 0xD0..=0xD7) => {
                let _ = m;
                self.pos += 2;
                Ok(())
            }
            Some(_) => Err(ImageError::BadData("missing restart marker")),
            None => {
                // The marker was not reached yet: find it.
                while let Some(&b) = self.data.get(self.pos) {
                    if b == 0xFF {
                        match self.data.get(self.pos + 1) {
                            Some(0xD0..=0xD7) => {
                                self.pos += 2;
                                return Ok(());
                            }
                            Some(0xFF) => self.pos += 1,
                            _ => return Err(ImageError::BadData("missing restart marker")),
                        }
                    } else {
                        self.pos += 1;
                    }
                }
                Err(ImageError::Truncated)
            }
        }
    }

    /// Position of the next marker after this scan.
    fn end(&self) -> usize {
        let mut p = self.pos;
        while p + 1 < self.data.len() {
            if self.data[p] == 0xFF
                && self.data[p + 1] != 0x00
                && !(0xD0..=0xD7).contains(&self.data[p + 1])
            {
                return p;
            }
            p += 1;
        }
        self.data.len()
    }
}

struct Component {
    id: u8,
    h: usize,
    v: usize,
    tq: usize,
    /// Blocks per row and column covering the padded MCU grid.
    bw: usize,
    bh: usize,
    /// Quantized coefficients, natural order, 64 per block.
    coefs: Vec<i16>,
    dc_pred: i32,
    dc_table: usize,
    ac_table: usize,
}

struct Frame {
    width: usize,
    height: usize,
    progressive: bool,
    comps: Vec<Component>,
    hmax: usize,
    vmax: usize,
    mcux: usize,
    mcuy: usize,
}

fn be16(b: &[u8], at: usize) -> Result<usize, ImageError> {
    match (b.get(at), b.get(at + 1)) {
        (Some(&h), Some(&l)) => Ok(usize::from(h) << 8 | usize::from(l)),
        _ => Err(ImageError::Truncated),
    }
}

/// Decodes a JPEG into straight RGBA8 (alpha 255).
pub fn decode_jpeg(bytes: &[u8], limits: &DecodeLimits) -> Result<RgbaImage, ImageError> {
    if !is_jpeg(bytes) {
        return Err(ImageError::BadSignature);
    }
    let mut qt = [[0u16; 64]; 4];
    let mut dc: [Option<Huffman>; 4] = [None, None, None, None];
    let mut ac: [Option<Huffman>; 4] = [None, None, None, None];
    let mut frame: Option<Frame> = None;
    let mut restart_interval = 0usize;
    let mut scans = 0u32;
    let mut adobe_transform: Option<u8> = None;
    let mut pos = 2usize;
    loop {
        // Next marker (fill bytes 0xFF are allowed).
        while bytes.get(pos) == Some(&0xFF) && bytes.get(pos + 1) == Some(&0xFF) {
            pos += 1;
        }
        let (Some(&0xFF), Some(&marker)) = (bytes.get(pos), bytes.get(pos + 1)) else {
            // Some files end without EOI after the last scan.
            if frame.as_ref().is_some_and(|f| !f.comps.is_empty()) && pos >= bytes.len() {
                break;
            }
            return Err(ImageError::Truncated);
        };
        pos += 2;
        match marker {
            0xD8 | 0x01 | 0xD0..=0xD7 => continue,
            0xD9 => break,
            _ => {}
        }
        let len = be16(bytes, pos)?;
        if len < 2 {
            return Err(ImageError::BadData("segment length"));
        }
        let seg = bytes.get(pos + 2..pos + len).ok_or(ImageError::Truncated)?;
        let next = pos + len;
        match marker {
            0xDB => {
                let mut p = 0;
                while p < seg.len() {
                    let pq = seg[p] >> 4;
                    let tq = usize::from(seg[p] & 15);
                    let table = qt
                        .get_mut(tq)
                        .ok_or(ImageError::BadData("quant table id"))?;
                    p += 1;
                    for &z in &ZIGZAG {
                        let v = if pq == 0 {
                            let v = *seg.get(p).ok_or(ImageError::Truncated)?;
                            p += 1;
                            u16::from(v)
                        } else {
                            let v = be16(seg, p)? as u16;
                            p += 2;
                            v
                        };
                        table[z] = v;
                    }
                }
            }
            0xC4 => {
                let mut p = 0;
                while p < seg.len() {
                    let class = seg[p] >> 4;
                    let id = usize::from(seg[p] & 15);
                    let counts: [u8; 16] = seg
                        .get(p + 1..p + 17)
                        .and_then(|c| c.try_into().ok())
                        .ok_or(ImageError::Truncated)?;
                    let n: usize = counts.iter().map(|c| usize::from(*c)).sum();
                    let values = seg
                        .get(p + 17..p + 17 + n)
                        .ok_or(ImageError::Truncated)?
                        .to_vec();
                    p += 17 + n;
                    let table = Huffman::new(&counts, values)?;
                    let slot = match class {
                        0 => dc.get_mut(id),
                        1 => ac.get_mut(id),
                        _ => None,
                    }
                    .ok_or(ImageError::BadData("huffman table id"))?;
                    *slot = Some(table);
                }
            }
            0xDD => {
                restart_interval = be16(seg, 0)?;
            }
            0xEE => {
                if seg.starts_with(b"Adobe") {
                    adobe_transform = seg.get(11).copied();
                }
            }
            0xC0..=0xC2 => {
                if frame.is_some() {
                    return Err(ImageError::BadData("two frames"));
                }
                let precision = *seg.first().ok_or(ImageError::Truncated)?;
                if precision != 8 {
                    return Err(ImageError::Unsupported(
                        "JPEG sample precision other than 8",
                    ));
                }
                let height = be16(seg, 1)?;
                let width = be16(seg, 3)?;
                let n = usize::from(*seg.get(5).ok_or(ImageError::Truncated)?);
                if width == 0 || height == 0 {
                    return Err(ImageError::Unsupported(
                        "JPEG without a height in the frame header",
                    ));
                }
                limits.check(width as u32, height as u32)?;
                if !(n == 1 || n == 3) {
                    return Err(ImageError::Unsupported(
                        "JPEG with other than 1 or 3 components",
                    ));
                }
                let mut comps = Vec::with_capacity(n);
                for i in 0..n {
                    let c = seg.get(6 + i * 3..9 + i * 3).ok_or(ImageError::Truncated)?;
                    let (h, v) = (usize::from(c[1] >> 4), usize::from(c[1] & 15));
                    if !(1..=4).contains(&h) || !(1..=4).contains(&v) || c[2] > 3 {
                        return Err(ImageError::BadData("component sampling"));
                    }
                    comps.push(Component {
                        id: c[0],
                        h,
                        v,
                        tq: usize::from(c[2]),
                        bw: 0,
                        bh: 0,
                        coefs: Vec::new(),
                        dc_pred: 0,
                        dc_table: 0,
                        ac_table: 0,
                    });
                }
                let hmax = comps.iter().map(|c| c.h).max().unwrap_or(1);
                let vmax = comps.iter().map(|c| c.v).max().unwrap_or(1);
                let mcux = width.div_ceil(8 * hmax);
                let mcuy = height.div_ceil(8 * vmax);
                for c in &mut comps {
                    c.bw = mcux * c.h;
                    c.bh = mcuy * c.v;
                    let blocks = c.bw.checked_mul(c.bh).ok_or(ImageError::TooLarge)?;
                    c.coefs = vec![0i16; blocks.checked_mul(64).ok_or(ImageError::TooLarge)?];
                }
                frame = Some(Frame {
                    width,
                    height,
                    progressive: marker == 0xC2,
                    comps,
                    hmax,
                    vmax,
                    mcux,
                    mcuy,
                });
            }
            0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => {
                return Err(ImageError::Unsupported(
                    "lossless, hierarchical or arithmetic JPEG",
                ));
            }
            0xDA => {
                scans += 1;
                if scans > MAX_SCANS {
                    return Err(ImageError::BadData("too many scans"));
                }
                let f = frame
                    .as_mut()
                    .ok_or(ImageError::BadData("scan before frame"))?;
                let ns = usize::from(*seg.first().ok_or(ImageError::Truncated)?);
                if ns == 0 || ns > 4 {
                    return Err(ImageError::BadData("scan components"));
                }
                let mut scan = Vec::with_capacity(ns);
                for i in 0..ns {
                    let id = *seg.get(1 + i * 2).ok_or(ImageError::Truncated)?;
                    let tables = *seg.get(2 + i * 2).ok_or(ImageError::Truncated)?;
                    let ci = f
                        .comps
                        .iter()
                        .position(|c| c.id == id)
                        .ok_or(ImageError::BadData("scan component id"))?;
                    let c = &mut f.comps[ci];
                    c.dc_table = usize::from(tables >> 4) & 3;
                    c.ac_table = usize::from(tables & 15) & 3;
                    scan.push(ci);
                }
                let tail = seg
                    .get(1 + ns * 2..4 + ns * 2)
                    .ok_or(ImageError::Truncated)?;
                let (ss, se, ah, al) = (
                    usize::from(tail[0]),
                    usize::from(tail[1]),
                    u32::from(tail[2] >> 4),
                    u32::from(tail[2] & 15),
                );
                if !f.progressive && (ss != 0 || se != 63 || ah != 0 || al != 0) {
                    // Some encoders write odd values; baseline ignores them.
                }
                if f.progressive && (se > 63 || ss > se || (ss == 0 && se != 0) || al > 13) {
                    return Err(ImageError::BadData("progressive scan parameters"));
                }
                let (ss, se) = if f.progressive { (ss, se) } else { (0, 63) };
                for c in &mut f.comps {
                    c.dc_pred = 0;
                }
                let mut eobrun = 0u32;
                let mut bits = Bits::new(bytes, next);
                decode_scan(
                    f,
                    &scan,
                    &dc,
                    &ac,
                    &mut bits,
                    restart_interval,
                    ScanParams { ss, se, ah, al },
                    &mut eobrun,
                )?;
                pos = bits.end();
                continue;
            }
            _ => {}
        }
        pos = next;
    }
    let f = frame.ok_or(ImageError::BadData("no frame"))?;
    if scans == 0 {
        return Err(ImageError::BadData("no scan"));
    }
    finish(f, &qt, adobe_transform)
}

#[derive(Clone, Copy)]
struct ScanParams {
    ss: usize,
    se: usize,
    ah: u32,
    al: u32,
}

/// Tables and parameters of one scan.
struct ScanCtx<'t> {
    dc: &'t [Option<Huffman>; 4],
    ac: &'t [Option<Huffman>; 4],
    p: ScanParams,
    progressive: bool,
}

fn decode_block(
    f: &mut Frame,
    ci: usize,
    bx: usize,
    by: usize,
    bits: &mut Bits<'_>,
    ctx: &ScanCtx<'_>,
    eobrun: &mut u32,
) -> Result<(), ImageError> {
    let c = f
        .comps
        .get_mut(ci)
        .ok_or(ImageError::BadData("component"))?;
    let at = (by * c.bw + bx) * 64;
    let Some(coefs) = c.coefs.get_mut(at..at + 64) else {
        return Err(ImageError::BadData("block outside the frame"));
    };
    let dct = ctx.dc.get(c.dc_table).and_then(|t| t.as_ref());
    let act = ctx.ac.get(c.ac_table).and_then(|t| t.as_ref());
    let p = ctx.p;
    if !ctx.progressive {
        decode_baseline(coefs, &mut c.dc_pred, dct, act, bits)
    } else if p.ss == 0 {
        decode_dc_progressive(coefs, &mut c.dc_pred, dct, bits, p)
    } else if p.ah == 0 {
        decode_ac_first(coefs, act, bits, p, eobrun)
    } else {
        decode_ac_refine(coefs, act, bits, p, eobrun)
    }
}

/// After each MCU: every `interval` MCUs, a restart marker resets the
/// predictors and the end-of-band run.
fn after_mcu(
    done: &mut usize,
    interval: usize,
    bits: &mut Bits<'_>,
    f: &mut Frame,
    eobrun: &mut u32,
) -> Result<(), ImageError> {
    *done += 1;
    if interval > 0 && (*done).is_multiple_of(interval) {
        bits.restart()?;
        for c in &mut f.comps {
            c.dc_pred = 0;
        }
        *eobrun = 0;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn decode_scan(
    f: &mut Frame,
    scan: &[usize],
    dc: &[Option<Huffman>; 4],
    ac: &[Option<Huffman>; 4],
    bits: &mut Bits<'_>,
    restart_interval: usize,
    p: ScanParams,
    eobrun: &mut u32,
) -> Result<(), ImageError> {
    let need_dc = p.ss == 0 && p.ah == 0;
    let need_ac = p.se > 0;
    for &ci in scan {
        let c = f.comps.get(ci).ok_or(ImageError::BadData("component"))?;
        if need_dc && dc.get(c.dc_table).is_none_or(|t| t.is_none()) {
            return Err(ImageError::BadData("missing DC table"));
        }
        if need_ac && ac.get(c.ac_table).is_none_or(|t| t.is_none()) {
            return Err(ImageError::BadData("missing AC table"));
        }
    }
    let ctx = ScanCtx {
        dc,
        ac,
        p,
        progressive: f.progressive,
    };
    let mut done = 0usize;
    if let [ci] = *scan {
        // Non-interleaved: the component's own block grid, not the padding.
        let (cw, ch) = {
            let c = f.comps.get(ci).ok_or(ImageError::BadData("component"))?;
            (
                (f.width * c.h).div_ceil(f.hmax).div_ceil(8),
                (f.height * c.v).div_ceil(f.vmax).div_ceil(8),
            )
        };
        let total = cw * ch;
        for i in 0..total {
            decode_block(f, ci, i % cw, i / cw, bits, &ctx, eobrun)?;
            if i + 1 < total {
                after_mcu(&mut done, restart_interval, bits, f, eobrun)?;
            }
        }
    } else {
        let total = f.mcux * f.mcuy;
        for m in 0..total {
            let (mx, my) = (m % f.mcux, m / f.mcux);
            for &ci in scan {
                let (h, v) = (f.comps[ci].h, f.comps[ci].v);
                for y in 0..v {
                    for x in 0..h {
                        decode_block(f, ci, mx * h + x, my * v + y, bits, &ctx, eobrun)?;
                    }
                }
            }
            if m + 1 < total {
                after_mcu(&mut done, restart_interval, bits, f, eobrun)?;
            }
        }
    }
    Ok(())
}

fn clamp16(v: i32) -> i16 {
    v.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
}

fn decode_baseline(
    coefs: &mut [i16],
    pred: &mut i32,
    dc: Option<&Huffman>,
    ac: Option<&Huffman>,
    bits: &mut Bits<'_>,
) -> Result<(), ImageError> {
    let (Some(dc), Some(ac)) = (dc, ac) else {
        return Err(ImageError::BadData("missing huffman table"));
    };
    let t = bits.decode(dc)?;
    *pred = pred
        .saturating_add(bits.receive_extend(u32::from(t)))
        .clamp(-DC_LIMIT, DC_LIMIT);
    coefs[0] = clamp16(*pred);
    let mut k = 1;
    while k < 64 {
        let rs = bits.decode(ac)?;
        let (r, s) = (usize::from(rs >> 4), u32::from(rs & 15));
        if s == 0 {
            if r == 15 {
                k += 16;
                continue;
            }
            break;
        }
        k += r;
        let Some(&z) = ZIGZAG.get(k) else {
            return Err(ImageError::BadData("coefficient index"));
        };
        coefs[z] = clamp16(bits.receive_extend(s));
        k += 1;
    }
    Ok(())
}

fn decode_dc_progressive(
    coefs: &mut [i16],
    pred: &mut i32,
    dc: Option<&Huffman>,
    bits: &mut Bits<'_>,
    p: ScanParams,
) -> Result<(), ImageError> {
    if p.ah == 0 {
        let dc = dc.ok_or(ImageError::BadData("missing DC table"))?;
        let t = bits.decode(dc)?;
        *pred = pred
            .saturating_add(bits.receive_extend(u32::from(t)))
            .clamp(-DC_LIMIT, DC_LIMIT);
        coefs[0] = clamp16(*pred << p.al);
    } else if bits.bit() {
        coefs[0] |= (1i32 << p.al) as i16;
    }
    Ok(())
}

fn decode_ac_first(
    coefs: &mut [i16],
    ac: Option<&Huffman>,
    bits: &mut Bits<'_>,
    p: ScanParams,
    eobrun: &mut u32,
) -> Result<(), ImageError> {
    if *eobrun > 0 {
        *eobrun -= 1;
        return Ok(());
    }
    let ac = ac.ok_or(ImageError::BadData("missing AC table"))?;
    let mut k = p.ss;
    while k <= p.se {
        let rs = bits.decode(ac)?;
        let (r, s) = (u32::from(rs >> 4), u32::from(rs & 15));
        if s == 0 {
            if r < 15 {
                *eobrun = (1 << r) - 1;
                if r > 0 {
                    *eobrun += bits.bits(r);
                }
                break;
            }
            k += 16;
            continue;
        }
        k += r as usize;
        let Some(&z) = ZIGZAG.get(k) else {
            return Err(ImageError::BadData("coefficient index"));
        };
        coefs[z] = clamp16(bits.receive_extend(s) * (1 << p.al));
        k += 1;
    }
    Ok(())
}

fn refine(coef: &mut i16, bits: &mut Bits<'_>, p1: i16) {
    if bits.bit() && (*coef & p1) == 0 {
        if *coef >= 0 {
            *coef = coef.saturating_add(p1);
        } else {
            *coef = coef.saturating_sub(p1);
        }
    }
}

fn decode_ac_refine(
    coefs: &mut [i16],
    ac: Option<&Huffman>,
    bits: &mut Bits<'_>,
    p: ScanParams,
    eobrun: &mut u32,
) -> Result<(), ImageError> {
    let p1 = (1i32 << p.al) as i16;
    let mut k = p.ss;
    if *eobrun == 0 {
        let ac = ac.ok_or(ImageError::BadData("missing AC table"))?;
        while k <= p.se {
            let rs = bits.decode(ac)?;
            let mut r = i32::from(rs >> 4);
            let s = rs & 15;
            let mut value: i16 = 0;
            if s != 0 {
                if s != 1 {
                    return Err(ImageError::BadData("refinement magnitude"));
                }
                value = if bits.bit() { p1 } else { -p1 };
            } else if r != 15 {
                *eobrun = 1 << r;
                if r > 0 {
                    *eobrun += bits.bits(r as u32);
                }
                break;
            }
            // Walk the band: correct the coefficients already nonzero and
            // skip `r` zero ones; the new value lands on the next zero.
            while k <= p.se {
                let z = ZIGZAG[k];
                if coefs[z] != 0 {
                    refine(&mut coefs[z], bits, p1);
                } else {
                    if r == 0 {
                        if value != 0 {
                            coefs[z] = value;
                        }
                        k += 1;
                        break;
                    }
                    r -= 1;
                }
                k += 1;
            }
        }
    }
    if *eobrun > 0 {
        while k <= p.se {
            let z = ZIGZAG[k];
            if coefs[z] != 0 {
                refine(&mut coefs[z], bits, p1);
            }
            k += 1;
        }
        *eobrun -= 1;
    }
    Ok(())
}

/// `cos((2x + 1) u pi / 16) * c(u) / 2`, `[x][u]`.
fn idct_table() -> &'static [[f32; 8]; 8] {
    static TABLE: std::sync::OnceLock<[[f32; 8]; 8]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [[0.0f32; 8]; 8];
        for (x, row) in t.iter_mut().enumerate() {
            for (u, v) in row.iter_mut().enumerate() {
                let c = if u == 0 {
                    std::f32::consts::FRAC_1_SQRT_2
                } else {
                    1.0
                };
                *v = c * 0.5 * (((2 * x + 1) * u) as f32 * std::f32::consts::PI / 16.0).cos();
            }
        }
        t
    })
}

/// Rounds a sample to `u8` the way `round().clamp(0, 255)` does, without a
/// library call per sample (values under zero clamp to zero either way).
#[inline(always)]
fn to_u8(v: f32) -> u8 {
    (v + 0.5).clamp(0.0, 255.0) as u8
}

/// Dequantizes and inverse-transforms one block into 8x8 samples.
///
/// Separable (a vertical pass, lane-parallel over the eight columns, then a
/// horizontal pass per row), each 1-D transform split into its even and odd
/// halves because `t[7 - x][u] = (-1)^u t[x][u]`: 32 multiplications instead
/// of 64. A block whose AC coefficients are all zero (flat areas, most of a
/// smooth photo) is one constant, and a coefficient row that is zero adds
/// nothing to the vertical pass.
fn idct_block(coefs: &[i16], q: &[u16; 64], out: &mut [u8; 64]) {
    if coefs.iter().skip(1).all(|&c| c == 0) {
        // t[x][0] * t[y][0] = 1/8 for every sample.
        let v = f32::from(coefs[0]) * f32::from(q[0]) * 0.125 + 128.0;
        out.fill(to_u8(v));
        return;
    }
    let t = idct_table();
    let mut f = [[0f32; 8]; 8];
    let mut live = [false; 8];
    for v in 0..8 {
        for u in 0..8 {
            let c = coefs[v * 8 + u];
            f[v][u] = f32::from(c) * f32::from(q[v * 8 + u]);
            live[v] |= c != 0;
        }
    }
    // Vertical: g[y][u] = sum_v t[y][v] f[v][u].
    let mut g = [[0f32; 8]; 8];
    for y in 0..4 {
        let mut even = [0f32; 8];
        let mut odd = [0f32; 8];
        for v in (0..8).step_by(2) {
            if live[v] {
                let w = t[y][v];
                for u in 0..8 {
                    even[u] += w * f[v][u];
                }
            }
        }
        for v in (1..8).step_by(2) {
            if live[v] {
                let w = t[y][v];
                for u in 0..8 {
                    odd[u] += w * f[v][u];
                }
            }
        }
        for u in 0..8 {
            g[y][u] = even[u] + odd[u];
            g[7 - y][u] = even[u] - odd[u];
        }
    }
    // Horizontal: out[y][x] = sum_u t[x][u] g[y][u].
    for y in 0..8 {
        let row = &g[y];
        for x in 0..4 {
            let tx = &t[x];
            let even = tx[0] * row[0] + tx[2] * row[2] + tx[4] * row[4] + tx[6] * row[6];
            let odd = tx[1] * row[1] + tx[3] * row[3] + tx[5] * row[5] + tx[7] * row[7];
            out[y * 8 + x] = to_u8(even + odd + 128.0);
            out[y * 8 + 7 - x] = to_u8(even - odd + 128.0);
        }
    }
}

/// For each output column, the two plane columns it blends and the weight of
/// the second: the centered bilinear sample of a subsampled component.
fn column_taps(width: usize, plane_w: usize, num: usize, den: usize) -> Vec<(u32, u32, f32)> {
    (0..width)
        .map(|x| {
            let sx = ((x as f32 + 0.5) * num as f32 / den as f32 - 0.5).max(0.0);
            let x0 = sx as usize;
            let x1 = (x0 + 1).min(plane_w - 1);
            (x0 as u32, x1 as u32, sx - x0 as f32)
        })
        .collect()
}

/// Row `y` of a subsampled component at full resolution, into `out`.
fn component_row(
    plane: &[u8],
    (pw, ph): (usize, usize),
    (h, v, hmax, vmax): (usize, usize, usize, usize),
    taps: &[(u32, u32, f32)],
    y: usize,
    out: &mut [u8],
) {
    let sy = ((y as f32 + 0.5) * v as f32 / vmax as f32 - 0.5).max(0.0);
    let y0 = sy as usize;
    let fy = sy - y0 as f32;
    let y1 = (y0 + 1).min(ph - 1);
    let top = &plane[y0 * pw..y0 * pw + pw];
    let bottom = &plane[y1 * pw..y1 * pw + pw];
    if h == hmax {
        // Only vertical: no horizontal blend.
        for ((o, &a), &b) in out.iter_mut().zip(top).zip(bottom) {
            *o = to_u8(f32::from(a) * (1.0 - fy) + f32::from(b) * fy);
        }
        return;
    }
    for (o, &(x0, x1, fx)) in out.iter_mut().zip(taps) {
        let (x0, x1) = (x0 as usize, x1 as usize);
        let t = f32::from(top[x0]) * (1.0 - fx) + f32::from(top[x1]) * fx;
        let b = f32::from(bottom[x0]) * (1.0 - fx) + f32::from(bottom[x1]) * fx;
        *o = to_u8(t * (1.0 - fy) + b * fy);
    }
}

fn finish(mut f: Frame, qt: &[[u16; 64]; 4], adobe: Option<u8>) -> Result<RgbaImage, ImageError> {
    // Samples per component, at the component's own resolution. Each
    // component's coefficients are freed once its plane is built, so the
    // peak is the planes plus the output, not the coefficients as well.
    let mut planes: Vec<(Vec<u8>, usize, usize)> = Vec::with_capacity(f.comps.len());
    for c in &mut f.comps {
        let (pw, ph) = (c.bw * 8, c.bh * 8);
        let mut plane = vec![0u8; pw * ph];
        let q = &qt[c.tq];
        let mut block = [0u8; 64];
        for by in 0..c.bh {
            for bx in 0..c.bw {
                let at = (by * c.bw + bx) * 64;
                idct_block(&c.coefs[at..at + 64], q, &mut block);
                for y in 0..8 {
                    let row = (by * 8 + y) * pw + bx * 8;
                    plane[row..row + 8].copy_from_slice(&block[y * 8..y * 8 + 8]);
                }
            }
        }
        c.coefs = Vec::new();
        planes.push((plane, pw, ph));
    }
    let (w, h) = (f.width, f.height);
    let mut pixels = vec![0u8; w * h * 4];
    // Adobe transform 0, or ids 'R','G','B': stored as RGB, not YCbCr.
    let rgb = f.comps.len() == 3
        && (adobe == Some(0)
            || (f.comps[0].id == b'R' && f.comps[1].id == b'G' && f.comps[2].id == b'B'));
    let n = f.comps.len();
    let taps: Vec<Vec<(u32, u32, f32)>> = f
        .comps
        .iter()
        .zip(&planes)
        .map(|(c, (_, pw, _))| {
            if c.h == f.hmax {
                Vec::new()
            } else {
                column_taps(w, *pw, c.h, f.hmax)
            }
        })
        .collect();
    // One row of each component at full resolution, reused for every line.
    let mut rows: Vec<Vec<u8>> = vec![vec![0u8; w]; n];
    for (y, line) in pixels.chunks_exact_mut(w * 4).enumerate() {
        for (i, row) in rows.iter_mut().enumerate() {
            let c = &f.comps[i];
            let (plane, pw, ph) = (&planes[i].0, planes[i].1, planes[i].2);
            if c.h == f.hmax && c.v == f.vmax {
                row.copy_from_slice(&plane[y * pw..y * pw + w]);
            } else {
                component_row(
                    plane,
                    (pw, ph),
                    (c.h, c.v, f.hmax, f.vmax),
                    &taps[i],
                    y,
                    row,
                );
            }
        }
        if n == 1 {
            for (px, &l) in line.as_chunks_mut::<4>().0.iter_mut().zip(&rows[0]) {
                px.copy_from_slice(&[l, l, l, 255]);
            }
        } else if rgb {
            for (x, px) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                px.copy_from_slice(&[rows[0][x], rows[1][x], rows[2][x], 255]);
            }
        } else {
            let (ry, rcb, rcr) = (&rows[0], &rows[1], &rows[2]);
            for (x, px) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let yy = f32::from(ry[x]);
                let cb = f32::from(rcb[x]) - 128.0;
                let cr = f32::from(rcr[x]) - 128.0;
                px.copy_from_slice(&[
                    to_u8(yy + 1.402 * cr),
                    to_u8(yy - 0.344_136 * cb - 0.714_136 * cr),
                    to_u8(yy + 1.772 * cb),
                    255,
                ]);
            }
        }
    }
    Ok(RgbaImage {
        width: w as u32,
        height: h as u32,
        pixels,
        premultiplied: false,
    })
}

#[cfg(test)]
mod idct_tests {
    use super::*;

    /// The definition: the 2-D transform as a double sum, no tricks.
    fn direct(coefs: &[i16; 64], q: &[u16; 64]) -> [u8; 64] {
        let t = idct_table();
        let mut out = [0u8; 64];
        for y in 0..8 {
            for x in 0..8 {
                let mut s = 0.0f64;
                for v in 0..8 {
                    for u in 0..8 {
                        let f = f64::from(coefs[v * 8 + u]) * f64::from(q[v * 8 + u]);
                        s += f64::from(t[y][v]) * f64::from(t[x][u]) * f;
                    }
                }
                out[y * 8 + x] = (s + 128.0).round().clamp(0.0, 255.0) as u8;
            }
        }
        out
    }

    fn lcg(state: &mut u64) -> u64 {
        *state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        *state >> 33
    }

    /// The even/odd split, the zero-row skip and the DC-only shortcut give
    /// the definition's samples, to one level (a tie may round the other way).
    #[test]
    fn the_fast_idct_matches_the_definition() {
        let mut seed = 7u64;
        let q: [u16; 64] = std::array::from_fn(|i| 1 + (i as u16 % 11));
        for density in [0usize, 1, 3, 10, 40, 64] {
            for _ in 0..200 {
                let mut coefs = [0i16; 64];
                for _ in 0..density {
                    let at = (lcg(&mut seed) % 64) as usize;
                    coefs[at] = (lcg(&mut seed) % 121) as i16 - 60;
                }
                let mut fast = [0u8; 64];
                idct_block(&coefs, &q, &mut fast);
                let slow = direct(&coefs, &q);
                for i in 0..64 {
                    assert!(
                        fast[i].abs_diff(slow[i]) <= 1,
                        "density {density}, sample {i}: {} against {}",
                        fast[i],
                        slow[i]
                    );
                }
            }
        }
    }
}
