//! VP8L, the WebP lossless bitstream (RFC 9649, section 3).
//!
//! Prefix-coded ARGB with LZ77 backward references and a color cache, under
//! up to four inverse transforms (predictor, color, subtract-green and color
//! indexing). The same entry point decodes the headerless stream of a
//! lossless-compressed `ALPH` chunk ([`decode_alpha_stream`]).
//!
//! Every count read from the stream is bounded before it sizes anything:
//! the pixel buffers come from dimensions already checked against
//! [`DecodeLimits`](super::super::DecodeLimits), prefix-code tables are built
//! only for the groups the entropy image really uses and their total size
//! has a budget, and reading past the end of the data is an error.

use super::super::ImageError;

/// Symbols of the green / length / cache alphabet before the color cache.
const NUM_LITERALS: usize = 256;
const NUM_LENGTH_CODES: usize = 24;
const NUM_DISTANCE_CODES: usize = 40;
const CODE_LENGTH_CODES: usize = 19;
const CODE_LENGTH_ORDER: [usize; CODE_LENGTH_CODES] = [
    17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
];
const MAX_CODE_LENGTH: usize = 15;
/// Bits resolved by one table lookup; longer codes take the canonical walk.
const ROOT_BITS: u32 = 8;
/// Upper bound of all prefix-code table entries of one image (4 bytes each).
const TABLE_BUDGET: usize = 16 << 20;

/// `(xi, yi)` of the 120 short distance codes (RFC 9649, figure 20): the
/// source pixel is `xi` columns left and `yi` rows up.
#[rustfmt::skip]
const DISTANCE_MAP: [(i8, u8); 120] = [
    (0, 1), (1, 0), (1, 1), (-1, 1), (0, 2), (2, 0), (1, 2), (-1, 2), (2, 1), (-2, 1), (2, 2), (-2, 2), (0, 3), (3, 0), (1, 3), (-1, 3), (3, 1), (-3, 1), (2, 3), (-2, 3), (3, 2), (-3, 2), (0, 4), (4, 0), (1, 4), (-1, 4), (4, 1), (-4, 1), (3, 3), (-3, 3), (2, 4), (-2, 4), (4, 2), (-4, 2), (0, 5), (3, 4), (-3, 4), (4, 3), (-4, 3), (5, 0), (1, 5), (-1, 5), (5, 1), (-5, 1), (2, 5), (-2, 5), (5, 2), (-5, 2), (4, 4), (-4, 4), (3, 5), (-3, 5), (5, 3), (-5, 3), (0, 6), (6, 0), (1, 6), (-1, 6), (6, 1), (-6, 1), (2, 6), (-2, 6), (6, 2), (-6, 2), (4, 5), (-4, 5), (5, 4), (-5, 4), (3, 6), (-3, 6), (6, 3), (-6, 3), (0, 7), (7, 0), (1, 7), (-1, 7), (5, 5), (-5, 5), (7, 1), (-7, 1), (4, 6), (-4, 6), (6, 4), (-6, 4), (2, 7), (-2, 7), (7, 2), (-7, 2), (3, 7), (-3, 7), (7, 3), (-7, 3), (5, 6), (-5, 6), (6, 5), (-6, 5), (8, 0), (4, 7), (-4, 7), (7, 4), (-7, 4), (8, 1), (8, 2), (6, 6), (-6, 6), (8, 3), (5, 7), (-5, 7), (7, 5), (-7, 5), (8, 4), (6, 7), (-6, 7), (7, 6), (-7, 6), (8, 5), (7, 7), (-7, 7), (8, 6), (8, 7),
];

const ERR_TRUNCATED: ImageError = ImageError::Truncated;

/// Least-significant-bit-first reader. Bits past the end read as zero and
/// are counted, so the decoder can reject a stream that ran out.
pub(super) struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u64,
    count: u32,
    /// Zero bits supplied past the end of `data`.
    overrun: u32,
}

impl<'a> BitReader<'a> {
    pub(super) fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            buf: 0,
            count: 0,
            overrun: 0,
        }
    }

    #[inline]
    fn refill(&mut self) {
        while self.count <= 56 {
            let byte = match self.data.get(self.pos) {
                Some(&b) => {
                    self.pos += 1;
                    b
                }
                None => {
                    self.overrun = self.overrun.saturating_add(8);
                    0
                }
            };
            self.buf |= u64::from(byte) << self.count;
            self.count += 8;
        }
    }

    /// The next `n <= 32` bits, not consumed.
    #[inline]
    fn peek(&mut self, n: u32) -> u32 {
        if self.count < n {
            self.refill();
        }
        (self.buf & ((1u64 << n) - 1)) as u32
    }

    #[inline]
    fn skip(&mut self, n: u32) {
        self.buf >>= n;
        self.count -= n;
    }

    /// Reads `n <= 32` bits.
    #[inline]
    pub(super) fn read(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        let v = self.peek(n);
        self.skip(n);
        v
    }

    /// `true` once bits beyond the end of the data have been consumed.
    #[inline]
    pub(super) fn exhausted(&self) -> bool {
        self.overrun > self.count
    }

    fn check(&self) -> Result<(), ImageError> {
        if self.exhausted() {
            Err(ERR_TRUNCATED)
        } else {
            Ok(())
        }
    }
}

/// A canonical prefix code. Lookup entries are `symbol << 4 | length`;
/// length 0 sends the decode to the canonical walk (codes over
/// [`ROOT_BITS`]).
#[derive(Default)]
struct PrefixCode {
    /// A one-symbol code: decoding reads no bits.
    single: Option<u16>,
    table: Vec<u32>,
    bits: u32,
    /// Codes of each length 1..=15, for the canonical walk.
    counts: [u16; MAX_CODE_LENGTH + 1],
    /// Symbols sorted by (length, value).
    sorted: Vec<u16>,
}

impl PrefixCode {
    /// Builds the code from its lengths. Returns the number of table entries
    /// used, for the image's budget. Like libwebp, only complete codes (or a
    /// single symbol) are accepted.
    fn build(lengths: &[u8]) -> Result<(Self, usize), ImageError> {
        let mut counts = [0u16; MAX_CODE_LENGTH + 1];
        let mut used = 0usize;
        let mut last = 0usize;
        for (s, &l) in lengths.iter().enumerate() {
            if l > 0 {
                counts[usize::from(l)] += 1;
                used += 1;
                last = s;
            }
        }
        if used == 0 {
            return Err(ImageError::BadData("empty prefix code"));
        }
        if used == 1 {
            let code = Self {
                single: Some(last as u16),
                ..Self::default()
            };
            return Ok((code, 1));
        }
        // Kraft sum: the tree must be exactly full.
        let mut left: i64 = 1;
        for &c in counts.iter().skip(1) {
            left = (left << 1) - i64::from(c);
            if left < 0 {
                return Err(ImageError::BadData("over-subscribed prefix code"));
            }
        }
        if left != 0 {
            return Err(ImageError::BadData("incomplete prefix code"));
        }
        let max_len = (1..=MAX_CODE_LENGTH)
            .rev()
            .find(|&l| counts[l] > 0)
            .unwrap_or(1) as u32;
        let bits = max_len.min(ROOT_BITS);
        // Offsets of each length in `sorted`, then the symbols.
        let mut offsets = [0usize; MAX_CODE_LENGTH + 2];
        for l in 1..=MAX_CODE_LENGTH {
            offsets[l + 1] = offsets[l] + usize::from(counts[l]);
        }
        let mut sorted = vec![0u16; used];
        let mut next_slot = offsets;
        for (s, &l) in lengths.iter().enumerate() {
            if l > 0 {
                let slot = &mut next_slot[usize::from(l)];
                sorted[*slot] = s as u16;
                *slot += 1;
            }
        }
        // Table: walk the canonical codes in order.
        let size = 1usize << bits;
        let mut table = vec![0u32; size];
        let mut code: u32 = 0;
        let mut index = 0usize;
        for len in 1..=MAX_CODE_LENGTH as u32 {
            for _ in 0..counts[len as usize] {
                if len <= bits {
                    let reversed = code.reverse_bits() >> (32 - len);
                    let entry = (u32::from(sorted[index]) << 4) | len;
                    let mut i = reversed as usize;
                    while i < size {
                        table[i] = entry;
                        i += 1 << len;
                    }
                }
                // Longer codes keep entry 0 under their root prefix.
                code += 1;
                index += 1;
            }
            code <<= 1;
        }
        Ok((
            Self {
                single: None,
                table,
                bits,
                counts,
                sorted,
            },
            size + used,
        ))
    }

    #[inline]
    fn read(&self, br: &mut BitReader<'_>) -> u16 {
        if let Some(s) = self.single {
            return s;
        }
        let peek = br.peek(MAX_CODE_LENGTH as u32);
        let entry = self.table[(peek & ((1 << self.bits) - 1)) as usize];
        if entry != 0 {
            br.skip(entry & 15);
            return (entry >> 4) as u16;
        }
        // Canonical walk, one bit at a time (first bit = most significant).
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for len in 1..=MAX_CODE_LENGTH {
            code |= ((peek >> (len - 1)) & 1) as i32;
            let count = i32::from(self.counts[len]);
            if code - first < count {
                br.skip(len as u32);
                let at = (index + code - first) as usize;
                return self.sorted.get(at).copied().unwrap_or(0);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        // A complete code always resolves within 15 bits.
        0
    }
}

/// The five codes of one prefix-code group.
#[derive(Default)]
struct Group {
    green: PrefixCode,
    red: PrefixCode,
    blue: PrefixCode,
    alpha: PrefixCode,
    distance: PrefixCode,
}

/// Reads one prefix code's lengths (simple or normal) for an alphabet of
/// `alphabet` symbols.
fn read_code_lengths(
    br: &mut BitReader<'_>,
    alphabet: usize,
    lengths: &mut Vec<u8>,
) -> Result<(), ImageError> {
    lengths.clear();
    lengths.resize(alphabet, 0);
    if br.read(1) == 1 {
        // Simple code length code: one or two symbols of length 1.
        let two = br.read(1) == 1;
        let first_8 = br.read(1) == 1;
        // Like libwebp, a symbol outside the alphabet is simply not part
        // of the code (an empty code is rejected when it is built).
        let s0 = br.read(if first_8 { 8 } else { 1 }) as usize;
        if let Some(l) = lengths.get_mut(s0) {
            *l = 1;
        }
        if two {
            let s1 = br.read(8) as usize;
            if let Some(l) = lengths.get_mut(s1) {
                *l = 1;
            }
        }
        return br.check();
    }
    let num_codes = 4 + br.read(4) as usize;
    let mut cl_lengths = [0u8; CODE_LENGTH_CODES];
    for &slot in CODE_LENGTH_ORDER.iter().take(num_codes) {
        cl_lengths[slot] = br.read(3) as u8;
    }
    let (cl_code, _) = PrefixCode::build(&cl_lengths)?;
    let mut max_symbol = alphabet;
    if br.read(1) == 1 {
        let length_bits = 2 + 2 * br.read(3);
        max_symbol = 2 + br.read(length_bits) as usize;
        if max_symbol > alphabet {
            return Err(ImageError::BadData("prefix code max_symbol"));
        }
    }
    let mut symbol = 0usize;
    let mut prev = 8u8;
    while symbol < alphabet {
        if max_symbol == 0 {
            break;
        }
        max_symbol -= 1;
        let code = cl_code.read(br);
        if code < 16 {
            lengths[symbol] = code as u8;
            symbol += 1;
            if code != 0 {
                prev = code as u8;
            }
        } else {
            let (extra, base, value) = match code {
                16 => (2, 3, prev),
                17 => (3, 3, 0),
                _ => (7, 11, 0),
            };
            let repeat = base + br.read(extra) as usize;
            if symbol + repeat > alphabet {
                return Err(ImageError::BadData("prefix code repeat overflow"));
            }
            lengths[symbol..symbol + repeat].fill(value);
            symbol += repeat;
        }
        if br.exhausted() {
            return Err(ERR_TRUNCATED);
        }
    }
    br.check()
}

/// `value` of an LZ77 prefix symbol (length or distance), reading its extra bits.
#[inline]
fn prefix_value(symbol: u16, br: &mut BitReader<'_>) -> usize {
    let symbol = u32::from(symbol);
    if symbol < 4 {
        return symbol as usize + 1;
    }
    let extra = (symbol - 2) >> 1;
    let offset = (2 + (symbol & 1)) << extra;
    (offset + br.read(extra)) as usize + 1
}

#[inline]
fn plane_to_distance(width: usize, code: usize) -> usize {
    if code > 120 {
        return code - 120;
    }
    let (xi, yi) = DISTANCE_MAP[code - 1];
    let dist = isize::from(xi) + (usize::from(yi) * width) as isize;
    if dist >= 1 {
        dist as usize
    } else {
        1
    }
}

fn div_round_up(n: usize, bits: u32) -> usize {
    (n + (1 << bits) - 1) >> bits
}

/// Decoding state shared by the main image and its sub-images.
struct Decoder<'a, 'b> {
    br: &'b mut BitReader<'a>,
    /// Prefix-table entries built so far (against [`TABLE_BUDGET`]).
    table_entries: usize,
}

enum Transform {
    Predictor { bits: u32, data: Vec<u32> },
    Color { bits: u32, data: Vec<u32> },
    SubtractGreen,
    ColorIndexing { bits: u32, palette: Vec<u32> },
}

impl Decoder<'_, '_> {
    /// Decodes an entropy-coded image of `width * height` ARGB pixels.
    /// `main` enables transforms and meta prefix codes (the ARGB image);
    /// sub-images have neither.
    fn image(&mut self, width: usize, height: usize, main: bool) -> Result<Vec<u32>, ImageError> {
        let mut transforms: Vec<(Transform, usize)> = Vec::new();
        let mut coded_width = width;
        if main {
            let mut seen = 0u8;
            while self.br.read(1) == 1 {
                let kind = self.br.read(2);
                if seen & (1 << kind) != 0 {
                    return Err(ImageError::BadData("repeated lossless transform"));
                }
                seen |= 1 << kind;
                let t = self.transform(kind, &mut coded_width, height)?;
                transforms.push(t);
            }
        }
        let pixels = self.coded(coded_width, height, main)?;
        let mut pixels = pixels;
        for (t, w) in transforms.iter().rev() {
            pixels = inverse_transform(t, pixels, *w, height)?;
        }
        Ok(pixels)
    }

    /// Reads one transform; returns it with the width it applies at.
    fn transform(
        &mut self,
        kind: u32,
        width: &mut usize,
        height: usize,
    ) -> Result<(Transform, usize), ImageError> {
        let w = *width;
        let t = match kind {
            0 | 1 => {
                let bits = self.br.read(3) + 2;
                let data = self.image(div_round_up(w, bits), div_round_up(height, bits), false)?;
                if kind == 0 {
                    Transform::Predictor { bits, data }
                } else {
                    Transform::Color { bits, data }
                }
            }
            2 => Transform::SubtractGreen,
            _ => {
                let size = self.br.read(8) as usize + 1;
                let bits = match size {
                    0..=2 => 3,
                    3..=4 => 2,
                    5..=16 => 1,
                    _ => 0,
                };
                let mut palette = self.image(size, 1, false)?;
                // Subtraction-coded: each entry adds to the previous one.
                for i in 1..palette.len() {
                    palette[i] = add_pixels(palette[i], palette[i - 1]);
                }
                // Out-of-table indices give transparent black.
                palette.resize(256, 0);
                *width = div_round_up(w, bits);
                Transform::ColorIndexing { bits, palette }
            }
        };
        Ok((t, w))
    }

    /// Color cache, (meta) prefix codes and the LZ77-coded pixels.
    fn coded(&mut self, width: usize, height: usize, main: bool) -> Result<Vec<u32>, ImageError> {
        let cache_bits = if self.br.read(1) == 1 {
            let bits = self.br.read(4);
            if !(1..=11).contains(&bits) {
                return Err(ImageError::BadData("color cache size"));
            }
            bits
        } else {
            0
        };
        // Meta prefix codes: the entropy image picks a group per block.
        let mut entropy: Option<(u32, usize, Vec<u32>)> = None;
        if main && self.br.read(1) == 1 {
            let bits = self.br.read(3) + 2;
            let ew = div_round_up(width, bits);
            let image = self.image(ew, div_round_up(height, bits), false)?;
            entropy = Some((bits, ew, image));
        }
        self.br.check()?;
        // Groups referenced by the entropy image, remapped densely: groups
        // that are never used are read (to advance) but not built.
        let mut num_groups = 1usize;
        let mut remap: Vec<u32> = Vec::new();
        if let Some((_, _, image)) = &mut entropy {
            let max = image.iter().map(|p| (p >> 8) & 0xffff).max().unwrap_or(0) as usize;
            num_groups = max + 1;
            // Kept groups are stored in index order, so number them that way.
            remap = vec![u32::MAX; num_groups];
            for p in image.iter() {
                remap[((p >> 8) & 0xffff) as usize] = 0;
            }
            for (next, r) in remap.iter_mut().filter(|r| **r == 0).enumerate() {
                *r = next as u32;
            }
            for p in image.iter_mut() {
                *p = remap[((*p >> 8) & 0xffff) as usize];
            }
        }
        let cache_size = if cache_bits > 0 {
            1usize << cache_bits
        } else {
            0
        };
        let alphabets = [
            NUM_LITERALS + NUM_LENGTH_CODES + cache_size,
            NUM_LITERALS,
            NUM_LITERALS,
            NUM_LITERALS,
            NUM_DISTANCE_CODES,
        ];
        let used = if remap.is_empty() {
            1
        } else {
            remap.iter().filter(|&&r| r != u32::MAX).count()
        };
        let mut groups: Vec<Group> = Vec::with_capacity(used);
        let mut lengths = Vec::with_capacity(alphabets[0]);
        for g in 0..num_groups {
            let keep = remap.is_empty() || remap[g] != u32::MAX;
            let mut codes: [PrefixCode; 5] = Default::default();
            for (code, &alphabet) in codes.iter_mut().zip(alphabets.iter()) {
                read_code_lengths(self.br, alphabet, &mut lengths)?;
                // Unused groups are validated too (as libwebp does), then dropped.
                let (built, entries) = PrefixCode::build(&lengths)?;
                if keep {
                    self.table_entries += entries;
                    if self.table_entries > TABLE_BUDGET {
                        return Err(ImageError::TooLarge);
                    }
                    *code = built;
                }
            }
            if keep {
                let [green, red, blue, alpha, distance] = codes;
                groups.push(Group {
                    green,
                    red,
                    blue,
                    alpha,
                    distance,
                });
            }
        }
        self.pixels(width, height, cache_bits, &groups, entropy.as_ref(), main)
    }

    fn pixels(
        &mut self,
        width: usize,
        height: usize,
        cache_bits: u32,
        groups: &[Group],
        entropy: Option<&(u32, usize, Vec<u32>)>,
        main: bool,
    ) -> Result<Vec<u32>, ImageError> {
        let total = width.checked_mul(height).ok_or(ImageError::TooLarge)?;
        let mut out = vec![0u32; total];
        let mut cache = ColorCache::new(cache_bits);
        let group_at = |x: usize, y: usize| -> usize {
            match entropy {
                Some((bits, ew, image)) => image[(y >> bits) * ew + (x >> bits)] as usize,
                None => 0,
            }
        };
        let mask = match entropy {
            Some((bits, _, _)) => (1usize << bits) - 1,
            None => usize::MAX,
        };
        let (mut x, mut y) = (0usize, 0usize);
        let mut pos = 0usize;
        let mut group = &groups[0];
        let br = &mut *self.br;
        while pos < total {
            if x & mask == 0 {
                group = &groups[group_at(x, y)];
            }
            let s = usize::from(group.green.read(br));
            if s < NUM_LITERALS {
                let r = u32::from(group.red.read(br));
                let b = u32::from(group.blue.read(br));
                let a = u32::from(group.alpha.read(br));
                let c = (a << 24) | (r << 16) | ((s as u32) << 8) | b;
                out[pos] = c;
                cache.insert(c);
                pos += 1;
                x += 1;
            } else if s < NUM_LITERALS + NUM_LENGTH_CODES {
                let length = prefix_value((s - NUM_LITERALS) as u16, br);
                let dist_symbol = group.distance.read(br);
                let dist = plane_to_distance(width, prefix_value(dist_symbol, br));
                if dist > pos || total - pos < length {
                    return Err(ImageError::BadData("lossless backward reference"));
                }
                for i in pos..pos + length {
                    let c = out[i - dist];
                    out[i] = c;
                    cache.insert(c);
                }
                pos += length;
                x += length;
                while x >= width {
                    x -= width;
                    y += 1;
                }
                if pos < total {
                    group = &groups[group_at(x, y)];
                }
                if br.exhausted() && pos < total {
                    return Err(ERR_TRUNCATED);
                }
                continue;
            } else {
                let key = s - NUM_LITERALS - NUM_LENGTH_CODES;
                let c = cache.get(key)?;
                out[pos] = c;
                cache.insert(c);
                pos += 1;
                x += 1;
            }
            if x >= width {
                x = 0;
                y += 1;
                if br.exhausted() && pos < total {
                    return Err(ERR_TRUNCATED);
                }
            }
        }
        // Sub-images must end inside the data; like libwebp, the main image
        // may read its last code's padding bits past the end.
        if !main {
            br.check()?;
        }
        Ok(out)
    }
}

/// The color cache: recent colors indexed by a multiplicative hash.
struct ColorCache {
    colors: Vec<u32>,
    shift: u32,
}

impl ColorCache {
    fn new(bits: u32) -> Self {
        Self {
            colors: vec![0; if bits > 0 { 1 << bits } else { 0 }],
            shift: 32 - bits,
        }
    }

    #[inline]
    fn insert(&mut self, c: u32) {
        if !self.colors.is_empty() {
            let i = (0x1e35_a7bd_u32.wrapping_mul(c) >> self.shift) as usize;
            self.colors[i] = c;
        }
    }

    #[inline]
    fn get(&self, key: usize) -> Result<u32, ImageError> {
        self.colors
            .get(key)
            .copied()
            .ok_or(ImageError::BadData("color cache index"))
    }
}

/// Per-channel addition modulo 256.
#[inline]
fn add_pixels(a: u32, b: u32) -> u32 {
    let ag = (a & 0xff00_ff00).wrapping_add(b & 0xff00_ff00) & 0xff00_ff00;
    let rb = (a & 0x00ff_00ff).wrapping_add(b & 0x00ff_00ff) & 0x00ff_00ff;
    ag | rb
}

#[inline]
fn average2(a: u32, b: u32) -> u32 {
    (((a ^ b) & 0xfefe_fefe) >> 1) + (a & b)
}

#[inline]
fn channel(p: u32, shift: u32) -> i32 {
    ((p >> shift) & 0xff) as i32
}

#[inline]
fn select(l: u32, t: u32, tl: u32) -> u32 {
    let mut pl = 0;
    let mut pt = 0;
    for shift in [24, 16, 8, 0] {
        pl += (channel(t, shift) - channel(tl, shift)).abs();
        pt += (channel(l, shift) - channel(tl, shift)).abs();
    }
    if pl < pt {
        l
    } else {
        t
    }
}

#[inline]
fn clamp_add_subtract_full(a: u32, b: u32, c: u32) -> u32 {
    let mut out = 0;
    for shift in [24, 16, 8, 0] {
        let v = (channel(a, shift) + channel(b, shift) - channel(c, shift)).clamp(0, 255);
        out |= (v as u32) << shift;
    }
    out
}

#[inline]
fn clamp_add_subtract_half(a: u32, b: u32) -> u32 {
    let mut out = 0;
    for shift in [24, 16, 8, 0] {
        let ca = channel(a, shift);
        let v = (ca + (ca - channel(b, shift)) / 2).clamp(0, 255);
        out |= (v as u32) << shift;
    }
    out
}

#[inline]
fn predict(mode: u32, l: u32, t: u32, tr: u32, tl: u32) -> u32 {
    match mode {
        0 => 0xff00_0000,
        1 => l,
        2 => t,
        3 => tr,
        4 => tl,
        5 => average2(average2(l, tr), t),
        6 => average2(l, tl),
        7 => average2(l, t),
        8 => average2(tl, t),
        9 => average2(t, tr),
        10 => average2(average2(l, tl), average2(t, tr)),
        11 => select(l, t, tl),
        12 => clamp_add_subtract_full(l, t, tl),
        13 => clamp_add_subtract_half(average2(l, t), tl),
        // Modes 14 and 15 are invalid; libwebp predicts black for them.
        _ => 0xff00_0000,
    }
}

#[inline]
fn color_delta(t: u8, c: u8) -> i32 {
    (i32::from(t as i8) * i32::from(c as i8)) >> 5
}

fn inverse_transform(
    t: &Transform,
    mut pixels: Vec<u32>,
    width: usize,
    height: usize,
) -> Result<Vec<u32>, ImageError> {
    match t {
        Transform::Predictor { bits, data } => {
            let tw = div_round_up(width, *bits);
            for y in 0..height {
                let row = y * width;
                for x in 0..width {
                    let i = row + x;
                    let pred = if y == 0 {
                        if x == 0 {
                            0xff00_0000
                        } else {
                            pixels[i - 1]
                        }
                    } else if x == 0 {
                        pixels[i - width]
                    } else {
                        let mode = (data[(y >> bits) * tw + (x >> bits)] >> 8) & 0xf;
                        // TR of the last column is the first pixel of this
                        // row, which the flat layout gives for free.
                        predict(
                            mode,
                            pixels[i - 1],
                            pixels[i - width],
                            pixels[i - width + 1],
                            pixels[i - width - 1],
                        )
                    };
                    pixels[i] = add_pixels(pixels[i], pred);
                }
            }
            Ok(pixels)
        }
        Transform::Color { bits, data } => {
            let tw = div_round_up(width, *bits);
            for y in 0..height {
                for x in 0..width {
                    let e = data[(y >> bits) * tw + (x >> bits)];
                    let (g2r, g2b, r2b) = (e as u8, (e >> 8) as u8, (e >> 16) as u8);
                    let p = &mut pixels[y * width + x];
                    let green = (*p >> 8) as u8;
                    let red = ((*p >> 16) as i32 + color_delta(g2r, green)) as u8;
                    let blue = (*p as i32 + color_delta(g2b, green) + color_delta(r2b, red)) as u8;
                    *p = (*p & 0xff00_ff00) | (u32::from(red) << 16) | u32::from(blue);
                }
            }
            Ok(pixels)
        }
        Transform::SubtractGreen => {
            for p in &mut pixels {
                let g = (*p >> 8) & 0xff;
                let rb = ((*p & 0x00ff_00ff) + ((g << 16) | g)) & 0x00ff_00ff;
                *p = (*p & 0xff00_ff00) | rb;
            }
            Ok(pixels)
        }
        Transform::ColorIndexing { bits, palette } => {
            if *bits == 0 {
                for p in &mut pixels {
                    *p = palette[((*p >> 8) & 0xff) as usize];
                }
                return Ok(pixels);
            }
            let packed_w = div_round_up(width, *bits);
            let total = width.checked_mul(height).ok_or(ImageError::TooLarge)?;
            let mut out = vec![0u32; total];
            let per = 1usize << bits;
            let bits_per = 8 >> bits;
            let mask = (1u32 << bits_per) - 1;
            for y in 0..height {
                for x in 0..width {
                    let packed = (pixels[y * packed_w + (x >> bits)] >> 8) & 0xff;
                    let index = (packed >> ((x & (per - 1)) * bits_per)) & mask;
                    out[y * width + x] = palette[index as usize];
                }
            }
            Ok(out)
        }
    }
}

/// Header fields of a `VP8L` chunk.
#[derive(Debug, Clone, Copy)]
pub(super) struct Header {
    pub width: u32,
    pub height: u32,
}

/// Reads the 5-byte VP8L header (signature, 14-bit dimensions, version).
pub(super) fn header(data: &[u8]) -> Result<Header, ImageError> {
    if data.len() < 5 {
        return Err(ERR_TRUNCATED);
    }
    if data[0] != 0x2f {
        return Err(ImageError::BadHeader("VP8L signature"));
    }
    let bits = u32::from_le_bytes([data[1], data[2], data[3], data[4]]);
    let width = (bits & 0x3fff) + 1;
    let height = ((bits >> 14) & 0x3fff) + 1;
    if bits >> 29 != 0 {
        return Err(ImageError::BadHeader("VP8L version"));
    }
    Ok(Header { width, height })
}

/// Decodes a whole `VP8L` chunk payload into ARGB (`0xAARRGGBB`) pixels.
/// The dimensions were checked against the limits by the caller.
pub(super) fn decode_argb(data: &[u8], header: Header) -> Result<Vec<u32>, ImageError> {
    let payload = data.get(5..).ok_or(ERR_TRUNCATED)?;
    let mut br = BitReader::new(payload);
    let mut dec = Decoder {
        br: &mut br,
        table_entries: 0,
    };
    dec.image(header.width as usize, header.height as usize, true)
}

/// Decodes the headerless lossless stream of an `ALPH` chunk: the alpha
/// values are the green channel.
pub(super) fn decode_alpha_stream(
    data: &[u8],
    width: usize,
    height: usize,
) -> Result<Vec<u8>, ImageError> {
    let mut br = BitReader::new(data);
    let mut dec = Decoder {
        br: &mut br,
        table_entries: 0,
    };
    let argb = dec.image(width, height, true)?;
    Ok(argb.iter().map(|p| (p >> 8) as u8).collect())
}
