//! zlib/DEFLATE decompression (RFC 1950 and RFC 1951), no external crate.
//!
//! Stored, fixed-Huffman and dynamic-Huffman blocks. Huffman codes are decoded
//! through one flat lookup table per code (indexed by the next `max_len` bits,
//! bit-reversed as DEFLATE stores them), so each symbol costs one table read.
//! The output never grows past the size the caller expects: a stream that
//! would inflate further is rejected (decompression bombs), and every read is
//! bounds-checked, so malformed input returns an error instead of panicking.
// Decoder inner loops; lengths are validated against the header before the loops, and per-byte get() is measurably slower.
#![allow(clippy::indexing_slicing)]
use super::deflate::adler32;
use super::InflateError;

/// Little-endian bit reader over a byte slice. Bits past the end read as zero
/// and are counted, so the caller can reject a stream that ran out.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u64,
    count: u32,
    /// Zero bits supplied past the end of `data`.
    overrun: u32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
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
                Some(b) => {
                    self.pos += 1;
                    *b
                }
                None => {
                    self.overrun += 8;
                    0
                }
            };
            self.buf |= u64::from(byte) << self.count;
            self.count += 8;
        }
    }

    #[inline]
    fn peek(&mut self, n: u32) -> u32 {
        if self.count < n {
            self.refill();
        }
        (self.buf & ((1u64 << n) - 1)) as u32
    }

    #[inline]
    fn consume(&mut self, n: u32) -> Result<(), InflateError> {
        self.buf >>= n;
        self.count -= n;
        // Bits handed out beyond the real input mean a truncated stream.
        if self.overrun > self.count {
            return Err(InflateError("truncated deflate stream"));
        }
        Ok(())
    }

    #[inline]
    fn bits(&mut self, n: u32) -> Result<u32, InflateError> {
        if n == 0 {
            return Ok(0);
        }
        let v = self.peek(n);
        self.consume(n)?;
        Ok(v)
    }

    /// Drops the bits up to the next byte boundary (stored blocks).
    fn align(&mut self) -> Result<(), InflateError> {
        let drop = self.count % 8;
        self.consume(drop)
    }

    /// Byte position of the next unread whole byte (after `align`).
    fn byte_pos(&self) -> usize {
        // Padding bits past the end never came from `data`.
        let real = self.count.saturating_sub(self.overrun) / 8;
        self.pos.saturating_sub(real as usize)
    }

    /// Restarts reading at byte `pos` (after a stored block's raw copy).
    fn seek(&mut self, pos: usize) {
        self.pos = pos;
        self.buf = 0;
        self.count = 0;
        self.overrun = 0;
    }
}

/// Flat Huffman table: entry = `symbol << 4 | length`, 0 = invalid code.
struct Huffman {
    table: Vec<u16>,
    bits: u32,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Result<Self, InflateError> {
        let max = u32::from(lengths.iter().copied().max().unwrap_or(0));
        if max > 15 {
            return Err(InflateError("code length over 15"));
        }
        let mut count = [0u16; 16];
        for &l in lengths {
            count[usize::from(l)] += 1;
        }
        count[0] = 0;
        // Over-subscribed codes are invalid; incomplete ones are allowed
        // (a single-code distance tree is common) and unused slots stay 0.
        let mut left: i32 = 1;
        for c in count.iter().skip(1) {
            left = (left << 1) - i32::from(*c);
            if left < 0 {
                return Err(InflateError("over-subscribed Huffman code"));
            }
        }
        let mut next = [0u32; 16];
        let mut code = 0u32;
        for len in 1..16 {
            code = (code + u32::from(count[len - 1])) << 1;
            next[len] = code;
        }
        let bits = max.max(1);
        let mut table = vec![0u16; 1usize << bits];
        for (symbol, &len) in lengths.iter().enumerate() {
            if len == 0 {
                continue;
            }
            let len32 = u32::from(len);
            let code = next[usize::from(len)];
            next[usize::from(len)] += 1;
            let reversed = code.reverse_bits() >> (32 - len32);
            let entry = ((symbol as u16) << 4) | len as u16;
            let step = 1usize << len32;
            let mut i = reversed as usize;
            while i < table.len() {
                table[i] = entry;
                i += step;
            }
        }
        Ok(Self { table, bits })
    }

    #[inline]
    fn decode(&self, input: &mut Bits<'_>) -> Result<u16, InflateError> {
        let index = input.peek(self.bits) as usize;
        let entry = self.table.get(index).copied().unwrap_or(0);
        let len = u32::from(entry & 15);
        if len == 0 {
            return Err(InflateError("invalid Huffman code"));
        }
        input.consume(len)?;
        Ok(entry >> 4)
    }
}

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CODE_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

fn fixed_tables() -> Result<(Huffman, Huffman), InflateError> {
    let mut lit = [0u8; 288];
    for (i, l) in lit.iter_mut().enumerate() {
        *l = match i {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
    }
    Ok((Huffman::new(&lit)?, Huffman::new(&[5u8; 30])?))
}

fn dynamic_tables(input: &mut Bits<'_>) -> Result<(Huffman, Huffman), InflateError> {
    let hlit = input.bits(5)? as usize + 257;
    let hdist = input.bits(5)? as usize + 1;
    let hclen = input.bits(4)? as usize + 4;
    if hlit > 286 || hdist > 30 {
        return Err(InflateError("too many length or distance codes"));
    }
    let mut code_lengths = [0u8; 19];
    for &slot in CODE_ORDER.iter().take(hclen) {
        code_lengths[slot] = input.bits(3)? as u8;
    }
    let codes = Huffman::new(&code_lengths)?;
    let mut lengths = vec![0u8; hlit + hdist];
    let mut i = 0;
    while i < lengths.len() {
        let symbol = codes.decode(input)?;
        let (value, repeat) = match symbol {
            0..=15 => (symbol as u8, 1),
            16 => {
                let previous = match i.checked_sub(1).and_then(|p| lengths.get(p)) {
                    Some(v) => *v,
                    None => return Err(InflateError("repeat with no previous length")),
                };
                (previous, 3 + input.bits(2)? as usize)
            }
            17 => (0, 3 + input.bits(3)? as usize),
            18 => (0, 11 + input.bits(7)? as usize),
            _ => return Err(InflateError("invalid code length symbol")),
        };
        if i + repeat > lengths.len() {
            return Err(InflateError("code lengths overflow"));
        }
        lengths[i..i + repeat].fill(value);
        i += repeat;
    }
    if lengths.get(256).copied().unwrap_or(0) == 0 {
        return Err(InflateError("missing end-of-block code"));
    }
    let (lit, dist) = lengths.split_at(hlit);
    Ok((Huffman::new(lit)?, Huffman::new(dist)?))
}

fn inflate_block(
    input: &mut Bits<'_>,
    out: &mut Vec<u8>,
    limit: usize,
    lit: &Huffman,
    dist: &Huffman,
) -> Result<(), InflateError> {
    loop {
        let symbol = lit.decode(input)?;
        if symbol < 256 {
            if out.len() >= limit {
                return Err(InflateError("stream inflates past the image size"));
            }
            out.push(symbol as u8);
            continue;
        }
        if symbol == 256 {
            return Ok(());
        }
        let index = usize::from(symbol - 257);
        let (Some(base), Some(extra)) = (LENGTH_BASE.get(index), LENGTH_EXTRA.get(index)) else {
            return Err(InflateError("invalid length symbol"));
        };
        let length = usize::from(*base) + input.bits(u32::from(*extra))? as usize;
        let dsym = usize::from(dist.decode(input)?);
        let (Some(dbase), Some(dextra)) = (DIST_BASE.get(dsym), DIST_EXTRA.get(dsym)) else {
            return Err(InflateError("invalid distance symbol"));
        };
        let distance = usize::from(*dbase) + input.bits(u32::from(*dextra))? as usize;
        if distance > out.len() {
            return Err(InflateError("distance before start of output"));
        }
        if out.len() + length > limit {
            return Err(InflateError("stream inflates past the image size"));
        }
        let start = out.len() - distance;
        if distance >= length {
            out.extend_from_within(start..start + length);
        } else {
            for k in 0..length {
                let byte = out[start + k];
                out.push(byte);
            }
        }
    }
}

/// Most bytes `input` DEFLATE bytes can inflate to. A 258-byte match costs at
/// least 2 bits once the tables are read, so the ratio never passes 1032:1; a
/// stored block only copies its input. The margin covers one final match.
pub(crate) fn max_inflated(input: usize) -> usize {
    input.saturating_mul(1032).saturating_add(258)
}

/// Up-front capacity for inflating `input` bytes into at most `limit`.
/// The size a header declares is untrusted, so the reservation is also bounded
/// by what the stream can produce and by 256 MiB; past it `Vec` grows as the
/// data really arrives. A tiny file that declares gigabytes costs nothing.
pub(crate) fn initial_capacity(input: usize, limit: usize) -> usize {
    limit.min(max_inflated(input)).min(256 << 20)
}

/// Raw DEFLATE into `out`, never past `limit` bytes. Returns the input bytes used.
pub(crate) fn inflate(data: &[u8], out: &mut Vec<u8>, limit: usize) -> Result<usize, InflateError> {
    let mut input = Bits::new(data);
    let mut fixed: Option<(Huffman, Huffman)> = None;
    loop {
        let last = input.bits(1)? == 1;
        match input.bits(2)? {
            0 => {
                input.align()?;
                let at = input.byte_pos();
                let header = data
                    .get(at..at + 4)
                    .ok_or(InflateError("truncated stored block"))?;
                let len = usize::from(u16::from_le_bytes([header[0], header[1]]));
                let nlen = u16::from_le_bytes([header[2], header[3]]);
                if len as u16 != !nlen {
                    return Err(InflateError("stored block length mismatch"));
                }
                let bytes = data
                    .get(at + 4..at + 4 + len)
                    .ok_or(InflateError("truncated stored block"))?;
                if out.len() + len > limit {
                    return Err(InflateError("stream inflates past the image size"));
                }
                out.extend_from_slice(bytes);
                input.seek(at + 4 + len);
            }
            1 => {
                if fixed.is_none() {
                    fixed = Some(fixed_tables()?);
                }
                if let Some((lit, dist)) = &fixed {
                    inflate_block(&mut input, out, limit, lit, dist)?;
                }
            }
            2 => {
                let (lit, dist) = dynamic_tables(&mut input)?;
                inflate_block(&mut input, out, limit, &lit, &dist)?;
            }
            _ => return Err(InflateError("reserved block type")),
        }
        if last {
            input.align()?;
            return Ok(input.byte_pos());
        }
    }
}

/// zlib stream (header, DEFLATE data, Adler-32) into at most `limit` bytes.
pub fn zlib_decompress(data: &[u8], limit: usize) -> Result<Vec<u8>, InflateError> {
    let (Some(&cmf), Some(&flg)) = (data.first(), data.get(1)) else {
        return Err(InflateError("truncated zlib header"));
    };
    if cmf & 0x0f != 8 || cmf >> 4 > 7 || (u16::from(cmf) * 256 + u16::from(flg)) % 31 != 0 {
        return Err(InflateError("invalid zlib header"));
    }
    if flg & 0x20 != 0 {
        return Err(InflateError("preset dictionary not supported"));
    }
    let body = data.get(2..).unwrap_or(&[]);
    let mut out = Vec::with_capacity(initial_capacity(body.len(), limit));
    let used = inflate(body, &mut out, limit)?;
    if let Some(sum) = body.get(used..used + 4) {
        let expected = u32::from_be_bytes([sum[0], sum[1], sum[2], sum[3]]);
        if expected != adler32(&out) {
            return Err(InflateError("Adler-32 mismatch"));
        }
    } else {
        return Err(InflateError("missing Adler-32"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_and_fixed_blocks() {
        // zlib of "hello" with a stored block.
        let stored = [
            0x78, 0x01, 0x01, 0x05, 0x00, 0xfa, 0xff, b'h', b'e', b'l', b'l', b'o', 0x06, 0x2c,
            0x02, 0x15,
        ];
        assert_eq!(zlib_decompress(&stored, 5).ok(), Some(b"hello".to_vec()));
        // Same bytes but the caller expects only 4: rejected, no panic.
        assert!(zlib_decompress(&stored, 4).is_err());
        // zlib.compress(b"aaaaaaaaaa") (fixed Huffman with a back-reference).
        let fixed = [
            0x78, 0x9c, 0x4b, 0x4c, 0x84, 0x01, 0x00, 0x14, 0xe1, 0x03, 0xcb,
        ];
        assert_eq!(zlib_decompress(&fixed, 10).ok(), Some(vec![b'a'; 10]));
    }

    #[test]
    fn garbage_never_panics() {
        let mut seed = 0x1234_5678u32;
        for len in 0..200 {
            let mut data = vec![0x78, 0x9c];
            for _ in 0..len {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                data.push((seed >> 24) as u8);
            }
            let _ = zlib_decompress(&data, 4096);
        }
    }
}
