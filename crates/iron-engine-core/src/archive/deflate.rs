//! zlib/DEFLATE compression (RFC 1950 and RFC 1951), no external crate.
//!
//! LZ77 over a 32 KiB window with hash chains (three-byte hash), lazy
//! matching from level 4, and per block the cheapest of a stored, a
//! fixed-Huffman and a dynamic-Huffman encoding. Huffman code lengths come
//! from the in-place minimum-redundancy algorithm of Moffat and Katajainen
//! and are limited to 15 bits (7 for the code-length code) by moving
//! leaves down the tree until the Kraft sum is exact. Every code has at
//! least two symbols, so any inflater (ours, zlib, browsers) reads it.
//!
//! Levels follow zlib: 0 stores, 1 to 3 take the first good match, 4 to 9
//! look one byte ahead and walk longer chains. The output is checked by
//! the tests against the in-house inflater and the `png` reference decoder.
// Encoder inner loops; every index is bounded by the window and
// the input length checked at the top of each loop, and per-byte get() is
// measurably slower in the match search.
#![allow(clippy::indexing_slicing)]

const WINDOW: usize = 1 << 15;
const WINDOW_MASK: usize = WINDOW - 1;
const HASH_BITS: u32 = 15;
const HASH_SIZE: usize = 1 << HASH_BITS;
const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 258;
/// Tokens per block before the block is closed (a new Huffman table then
/// follows the data's statistics).
const BLOCK_TOKENS: usize = 1 << 14;
/// No position: the chains store `position + 1`.
const NIL: u32 = 0;

/// Search effort of a level: `(good, lazy, nice, chain)` as in zlib. A match
/// of `good` or longer cuts the chain to a quarter; with lazy matching a
/// match of `lazy` or longer is taken without looking ahead; a match of
/// `nice` ends the search; `chain` is the most candidates tried.
#[derive(Clone, Copy)]
struct Effort {
    good: usize,
    lazy: usize,
    nice: usize,
    chain: usize,
    lazy_matching: bool,
}

fn effort(level: u8) -> Effort {
    let (good, lazy, nice, chain, lazy_matching) = match level {
        1 => (4, 4, 8, 4, false),
        2 => (4, 5, 16, 8, false),
        3 => (4, 6, 32, 32, false),
        4 => (4, 4, 16, 16, true),
        5 => (8, 16, 32, 32, true),
        6 => (8, 16, 128, 128, true),
        7 => (8, 32, 128, 256, true),
        8 => (32, 128, 258, 1024, true),
        _ => (32, 258, 258, 4096, true),
    };
    Effort {
        good,
        lazy,
        nice,
        chain,
        lazy_matching,
    }
}

/// Compresses `data` into a zlib stream (header, DEFLATE data, Adler-32).
/// `level` 0 stores the data, 1 is the fastest and 9 the smallest; values
/// above 9 count as 9.
pub fn zlib_compress(data: &[u8], level: u8) -> Vec<u8> {
    let level = level.min(9);
    let mut out = Vec::with_capacity(data.len() / 2 + 64);
    // CMF: deflate, 32 KiB window. FLG: the level hint, and the check bits
    // that make CMF * 256 + FLG a multiple of 31.
    let cmf: u8 = 0x78;
    let hint: u8 = match level {
        0 | 1 => 0,
        2..=5 => 1,
        6 => 2,
        _ => 3,
    };
    let mut flg = hint << 6;
    flg += (31 - ((u16::from(cmf) * 256 + u16::from(flg)) % 31) as u8) % 31;
    out.push(cmf);
    out.push(flg);
    deflate_into(data, level, &mut out);
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

/// Adler-32 of `data` (RFC 1950).
pub(crate) fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    // 5552 bytes is the most that cannot overflow `b` before the modulo.
    for chunk in data.chunks(5552) {
        for &byte in chunk {
            a += u32::from(byte);
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

// ------------------------------------------------------------ bit writer --

struct Bits<'a> {
    out: &'a mut Vec<u8>,
    buf: u64,
    count: u32,
}

impl<'a> Bits<'a> {
    fn new(out: &'a mut Vec<u8>) -> Self {
        Self {
            out,
            buf: 0,
            count: 0,
        }
    }

    /// Writes the low `n` bits of `value` (n <= 32), least significant first.
    #[inline]
    fn put(&mut self, value: u32, n: u32) {
        self.buf |= u64::from(value) << self.count;
        self.count += n;
        if self.count >= 32 {
            self.out.extend_from_slice(&(self.buf as u32).to_le_bytes());
            self.buf >>= 32;
            self.count -= 32;
        }
    }

    /// Pads to a byte boundary with zero bits and writes what is buffered.
    fn align(&mut self) {
        while self.count > 0 {
            self.out.push(self.buf as u8);
            self.buf >>= 8;
            self.count = self.count.saturating_sub(8);
        }
        self.buf = 0;
    }
}

// --------------------------------------------------------------- symbols --

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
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
/// Order in which the code-length code lengths are sent.
const CL_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// Index (0..29) of the length code of a match of `len` (3..=258).
#[inline]
fn len_index(len: usize) -> usize {
    if len == MAX_MATCH {
        return 28;
    }
    let x = len - MIN_MATCH;
    if x < 8 {
        return x;
    }
    let b = (usize::BITS - 1 - x.leading_zeros()) as usize;
    4 * (b - 1) + ((x >> (b - 2)) & 3)
}

/// Index (0..30) of the distance code of `dist` (1..=32768).
#[inline]
fn dist_index(dist: usize) -> usize {
    let x = dist - 1;
    if x < 4 {
        return x;
    }
    let b = (usize::BITS - 1 - x.leading_zeros()) as usize;
    2 * b + ((x >> (b - 1)) & 1)
}

/// One LZ77 token: a literal byte, or a match packed as
/// `MATCH | (len - 3) << 16 | (dist - 1)`.
type Token = u32;
const MATCH: u32 = 1 << 31;

#[inline]
fn match_token(len: usize, dist: usize) -> Token {
    MATCH | ((len - MIN_MATCH) as u32) << 16 | (dist - 1) as u32
}

// ---------------------------------------------------------------- huffman --

/// Code lengths (at most `limit` bits) for `freqs`. Symbols with a zero
/// frequency get length 0. The caller guarantees at least two used symbols.
fn code_lengths(freqs: &[u32], limit: u32) -> Vec<u8> {
    let mut used: Vec<(u32, usize)> = freqs
        .iter()
        .enumerate()
        .filter(|(_, f)| **f > 0)
        .map(|(i, f)| (*f, i))
        .collect();
    let mut lengths = vec![0u8; freqs.len()];
    match used.len() {
        0 => return lengths,
        1 => {
            lengths[used[0].1] = 1;
            return lengths;
        }
        _ => {}
    }
    used.sort_unstable();
    let mut a: Vec<u32> = used.iter().map(|(f, _)| *f).collect();
    minimum_redundancy(&mut a);
    // Count the codes of each length, then fold everything past the limit
    // into it and move leaves down until the Kraft sum is exactly one.
    let mut counts = vec![0u32; a.iter().copied().max().unwrap_or(1) as usize + 1];
    for depth in &a {
        counts[*depth as usize] += 1;
    }
    let limit = limit as usize;
    if counts.len() <= limit {
        counts.resize(limit + 1, 0);
    }
    let over: u32 = counts[limit + 1..].iter().sum();
    counts.truncate(limit + 1);
    counts[limit] += over;
    let mut total: u64 = (1..=limit)
        .map(|i| u64::from(counts[i]) << (limit - i))
        .sum();
    while total != 1u64 << limit {
        counts[limit] -= 1;
        for i in (1..limit).rev() {
            if counts[i] != 0 {
                counts[i] -= 1;
                counts[i + 1] += 2;
                break;
            }
        }
        total -= 1;
    }
    // The rarest symbols (front of `used`) take the longest codes.
    let mut next = used.len();
    for (len, &count) in counts.iter().enumerate().skip(1) {
        for _ in 0..count {
            next -= 1;
            lengths[used[next].1] = len as u8;
        }
    }
    lengths
}

/// Moffat and Katajainen, "In-Place Calculation of Minimum-Redundancy
/// Codes" (1995): `a` holds frequencies in ascending order and is replaced
/// by the code length of each (unbounded).
fn minimum_redundancy(a: &mut [u32]) {
    let n = a.len();
    if n < 2 {
        if let Some(first) = a.first_mut() {
            *first = 1;
        }
        return;
    }
    a[0] += a[1];
    let (mut root, mut leaf) = (0usize, 2usize);
    for next in 1..n - 1 {
        if leaf >= n || a[root] < a[leaf] {
            a[next] = a[root];
            a[root] = next as u32;
            root += 1;
        } else {
            a[next] = a[leaf];
            leaf += 1;
        }
        if leaf >= n || (root < next && a[root] < a[leaf]) {
            a[next] += a[root];
            a[root] = next as u32;
            root += 1;
        } else {
            a[next] += a[leaf];
            leaf += 1;
        }
    }
    a[n - 2] = 0;
    for next in (0..n - 2).rev() {
        a[next] = a[a[next] as usize] + 1;
    }
    let (mut avail, mut used, mut depth) = (1i64, 0i64, 0u32);
    let (mut root, mut next) = (n as i64 - 2, n as i64 - 1);
    while avail > 0 {
        while root >= 0 && a[root as usize] == depth {
            used += 1;
            root -= 1;
        }
        while avail > used {
            a[next as usize] = depth;
            next -= 1;
            avail -= 1;
        }
        avail = 2 * used;
        depth += 1;
        used = 0;
    }
}

/// Canonical codes for `lengths`, bit-reversed as DEFLATE sends them.
fn codes(lengths: &[u8]) -> Vec<u16> {
    let mut count = [0u16; 16];
    for &l in lengths {
        count[l as usize] += 1;
    }
    count[0] = 0;
    let mut next = [0u16; 16];
    let mut code = 0u16;
    for bits in 1..16 {
        code = (code + count[bits - 1]) << 1;
        next[bits] = code;
    }
    lengths
        .iter()
        .map(|&l| {
            if l == 0 {
                return 0;
            }
            let c = next[l as usize];
            next[l as usize] += 1;
            c.reverse_bits() >> (16 - u32::from(l))
        })
        .collect()
}

/// A Huffman code ready to write: lengths and reversed codes.
struct Code {
    lengths: Vec<u8>,
    codes: Vec<u16>,
}

impl Code {
    fn new(lengths: Vec<u8>) -> Self {
        let codes = codes(&lengths);
        Self { lengths, codes }
    }

    #[inline]
    fn put(&self, bits: &mut Bits<'_>, symbol: usize) {
        bits.put(
            u32::from(self.codes[symbol]),
            u32::from(self.lengths[symbol]),
        );
    }

    fn fixed() -> (Self, Self) {
        let mut lit = vec![8u8; 288];
        lit[144..256].fill(9);
        lit[256..280].fill(7);
        (Self::new(lit), Self::new(vec![5u8; 30]))
    }
}

/// Run-length form of the code lengths: `(symbol, extra bits value)`.
fn run_lengths(lengths: &[u8]) -> Vec<(u8, u8)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < lengths.len() {
        let value = lengths[i];
        let mut run = 1;
        while i + run < lengths.len() && lengths[i + run] == value {
            run += 1;
        }
        i += run;
        if value == 0 {
            while run >= 11 {
                let n = run.min(138);
                out.push((18, (n - 11) as u8));
                run -= n;
            }
            if run >= 3 {
                out.push((17, (run - 3) as u8));
                run = 0;
            }
        } else {
            out.push((value, 0));
            run -= 1;
            while run >= 3 {
                let n = run.min(6);
                out.push((16, (n - 3) as u8));
                run -= n;
            }
        }
        for _ in 0..run {
            out.push((value, 0));
        }
    }
    out
}

const CL_EXTRA: [u32; 19] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 3, 7];

// ----------------------------------------------------------------- blocks --

/// Symbol frequencies of a block.
fn frequencies(tokens: &[Token]) -> (Vec<u32>, Vec<u32>) {
    let mut lit = vec![0u32; 286];
    let mut dist = vec![0u32; 30];
    for &t in tokens {
        if t & MATCH == 0 {
            lit[t as usize] += 1;
        } else {
            let len = ((t >> 16) & 0x1ff) as usize + MIN_MATCH;
            lit[257 + len_index(len)] += 1;
            dist[dist_index((t & 0xffff) as usize + 1)] += 1;
        }
    }
    lit[256] = 1;
    // At least two codes in each tree (zlib's rule): every inflater accepts
    // a complete code, and some refuse one with a single symbol.
    for freqs in [&mut lit, &mut dist] {
        let mut missing = 2usize.saturating_sub(freqs.iter().filter(|f| **f > 0).count());
        for f in freqs.iter_mut() {
            if missing == 0 {
                break;
            }
            if *f == 0 {
                *f = 1;
                missing -= 1;
            }
        }
    }
    (lit, dist)
}

/// Bits of the block's data (symbols and extra bits) under the given lengths.
fn data_bits(tokens: &[Token], lit: &[u8], dist: &[u8]) -> u64 {
    let mut total = u64::from(lit[256]);
    for &t in tokens {
        if t & MATCH == 0 {
            total += u64::from(lit[t as usize]);
        } else {
            let li = len_index(((t >> 16) & 0x1ff) as usize + MIN_MATCH);
            let di = dist_index((t & 0xffff) as usize + 1);
            total += u64::from(lit[257 + li]) + u64::from(LEN_EXTRA[li]);
            total += u64::from(dist[di]) + u64::from(DIST_EXTRA[di]);
        }
    }
    total
}

/// The dynamic header of a block: trimmed lengths, their run-length form
/// and the code-length code.
struct DynamicHeader {
    hlit: usize,
    hdist: usize,
    runs: Vec<(u8, u8)>,
    cl: Code,
    hclen: usize,
}

impl DynamicHeader {
    fn new(lit: &[u8], dist: &[u8]) -> Self {
        let hlit = lit
            .iter()
            .rposition(|l| *l != 0)
            .map_or(257, |p| (p + 1).max(257));
        let hdist = dist.iter().rposition(|l| *l != 0).map_or(1, |p| p + 1);
        let mut all = lit[..hlit].to_vec();
        all.extend_from_slice(&dist[..hdist]);
        let runs = run_lengths(&all);
        let mut cl_freq = [0u32; 19];
        for (sym, _) in &runs {
            cl_freq[*sym as usize] += 1;
        }
        let mut missing = 2usize.saturating_sub(cl_freq.iter().filter(|f| **f > 0).count());
        for f in cl_freq.iter_mut() {
            if missing == 0 {
                break;
            }
            if *f == 0 {
                *f = 1;
                missing -= 1;
            }
        }
        let cl = Code::new(code_lengths(&cl_freq, 7));
        let hclen = CL_ORDER
            .iter()
            .rposition(|&s| cl.lengths[s] != 0)
            .map_or(4, |p| (p + 1).max(4));
        Self {
            hlit,
            hdist,
            runs,
            cl,
            hclen,
        }
    }

    fn bits(&self) -> u64 {
        let mut total = 5 + 5 + 4 + 3 * self.hclen as u64;
        for (sym, _) in &self.runs {
            total += u64::from(self.cl.lengths[*sym as usize]) + u64::from(CL_EXTRA[*sym as usize]);
        }
        total
    }

    fn write(&self, bits: &mut Bits<'_>) {
        bits.put((self.hlit - 257) as u32, 5);
        bits.put((self.hdist - 1) as u32, 5);
        bits.put((self.hclen - 4) as u32, 4);
        for &s in CL_ORDER.iter().take(self.hclen) {
            bits.put(u32::from(self.cl.lengths[s]), 3);
        }
        for &(sym, extra) in &self.runs {
            self.cl.put(bits, sym as usize);
            let n = CL_EXTRA[sym as usize];
            if n > 0 {
                bits.put(u32::from(extra), n);
            }
        }
    }
}

fn write_tokens(bits: &mut Bits<'_>, tokens: &[Token], lit: &Code, dist: &Code) {
    for &t in tokens {
        if t & MATCH == 0 {
            lit.put(bits, t as usize);
        } else {
            let len = ((t >> 16) & 0x1ff) as usize + MIN_MATCH;
            let d = (t & 0xffff) as usize + 1;
            let li = len_index(len);
            lit.put(bits, 257 + li);
            if LEN_EXTRA[li] > 0 {
                bits.put(
                    (len - usize::from(LEN_BASE[li])) as u32,
                    u32::from(LEN_EXTRA[li]),
                );
            }
            let di = dist_index(d);
            dist.put(bits, di);
            if DIST_EXTRA[di] > 0 {
                bits.put(
                    (d - usize::from(DIST_BASE[di])) as u32,
                    u32::from(DIST_EXTRA[di]),
                );
            }
        }
    }
    lit.put(bits, 256);
}

/// Writes stored blocks for `raw` (each at most 65 535 bytes).
fn write_stored(bits: &mut Bits<'_>, raw: &[u8], last: bool) {
    let mut chunks = raw.chunks(65_535).peekable();
    if raw.is_empty() {
        bits.put(u32::from(last), 3);
        bits.align();
        bits.out.extend_from_slice(&[0, 0, 0xff, 0xff]);
        return;
    }
    while let Some(chunk) = chunks.next() {
        let final_block = last && chunks.peek().is_none();
        bits.put(u32::from(final_block), 3);
        bits.align();
        let len = chunk.len() as u16;
        bits.out.extend_from_slice(&len.to_le_bytes());
        bits.out.extend_from_slice(&(!len).to_le_bytes());
        bits.out.extend_from_slice(chunk);
    }
}

/// Writes one block of `tokens` (covering `raw`) in its cheapest form.
fn write_block(bits: &mut Bits<'_>, tokens: &[Token], raw: &[u8], last: bool) {
    let (lit_freq, dist_freq) = frequencies(tokens);
    let lit = Code::new(code_lengths(&lit_freq, 15));
    let dist = Code::new(code_lengths(&dist_freq, 15));
    let header = DynamicHeader::new(&lit.lengths, &dist.lengths);
    let dynamic = 3 + header.bits() + data_bits(tokens, &lit.lengths, &dist.lengths);
    let (fixed_lit, fixed_dist) = Code::fixed();
    let fixed = 3 + data_bits(tokens, &fixed_lit.lengths, &fixed_dist.lengths);
    // A stored block: header, padding to the byte (at most 7), LEN/NLEN.
    let stored = (raw.len() as u64 + 5 * raw.len().div_ceil(65_535).max(1) as u64) * 8 + 7;
    if stored < dynamic && stored < fixed {
        write_stored(bits, raw, last);
    } else if fixed <= dynamic {
        bits.put(u32::from(last) | 1 << 1, 3);
        write_tokens(bits, tokens, &fixed_lit, &fixed_dist);
    } else {
        bits.put(u32::from(last) | 2 << 1, 3);
        header.write(bits);
        write_tokens(bits, tokens, &lit, &dist);
    }
}

// ------------------------------------------------------------------- LZ77 --

struct Matcher {
    head: Vec<u32>,
    prev: Vec<u32>,
}

#[inline]
fn hash(data: &[u8], pos: usize) -> usize {
    let v = u32::from(data[pos]) | u32::from(data[pos + 1]) << 8 | u32::from(data[pos + 2]) << 16;
    (v.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
}

impl Matcher {
    fn new() -> Self {
        Self {
            head: vec![NIL; HASH_SIZE],
            prev: vec![NIL; WINDOW],
        }
    }

    /// Adds `pos` to its hash chain (needs three bytes from `pos`).
    #[inline]
    fn insert(&mut self, data: &[u8], pos: usize) {
        if pos + MIN_MATCH <= data.len() {
            let h = hash(data, pos);
            self.prev[pos & WINDOW_MASK] = self.head[h];
            self.head[h] = pos as u32 + 1;
        }
    }

    /// Longest match for `pos` among the chain, longer than `better_than`:
    /// `(len, dist)`, `len == 0` when none.
    #[inline]
    fn longest(&self, data: &[u8], pos: usize, better_than: usize, e: &Effort) -> (usize, usize) {
        let max = (data.len() - pos).min(MAX_MATCH);
        if max < MIN_MATCH || better_than >= max {
            return (0, 0);
        }
        let mut chain = if better_than >= e.good {
            e.chain / 4
        } else {
            e.chain
        };
        let (mut best_len, mut best_dist) = (better_than.max(MIN_MATCH - 1), 0);
        let mut candidate = self.head[hash(data, pos)];
        let here = &data[pos..pos + max];
        while candidate != NIL && chain > 0 {
            let at = candidate as usize - 1;
            if at >= pos || pos - at > WINDOW {
                break;
            }
            chain -= 1;
            // The byte that would make this match the best one decides first.
            if data[at + best_len] == here[best_len] && data[at] == here[0] {
                let len = common_prefix(&data[at..at + max], here);
                if len > best_len {
                    best_len = len;
                    best_dist = pos - at;
                    if len >= e.nice || len == max {
                        break;
                    }
                }
            }
            let next = self.prev[at & WINDOW_MASK];
            // An older entry overwritten by a newer position ends the chain.
            if next != NIL && next as usize > at {
                break;
            }
            candidate = next;
        }
        if best_dist == 0 {
            (0, 0)
        } else {
            (best_len, best_dist)
        }
    }
}

/// Length of the common prefix of two equally long slices, eight bytes at a
/// time.
#[inline]
fn common_prefix(a: &[u8], b: &[u8]) -> usize {
    let n = a.len().min(b.len());
    let mut i = 0;
    while i + 8 <= n {
        let x = u64::from_le_bytes([
            a[i],
            a[i + 1],
            a[i + 2],
            a[i + 3],
            a[i + 4],
            a[i + 5],
            a[i + 6],
            a[i + 7],
        ]) ^ u64::from_le_bytes([
            b[i],
            b[i + 1],
            b[i + 2],
            b[i + 3],
            b[i + 4],
            b[i + 5],
            b[i + 6],
            b[i + 7],
        ]);
        if x != 0 {
            return i + (x.trailing_zeros() / 8) as usize;
        }
        i += 8;
    }
    while i < n && a[i] == b[i] {
        i += 1;
    }
    i
}

/// Raw DEFLATE of `data` at `level` into `out`.
pub(crate) fn deflate_into(data: &[u8], level: u8, out: &mut Vec<u8>) {
    deflate_segment_into(data, level, true, out);
}

/// Raw DEFLATE of `data` as one independent segment of a longer
/// stream: no match reaches before `data`, and the segment ends on a byte
/// boundary. The `last` segment ends with the final block; any other ends
/// with an empty non-final stored block (zlib's full flush), so the next
/// segment is appended as is and each one inflates on its own once the
/// earlier ones are skipped (the MSIX block map compresses its 64 KiB
/// blocks this way).
pub(crate) fn deflate_segment_into(data: &[u8], level: u8, last: bool, out: &mut Vec<u8>) {
    let mut bits = Bits::new(out);
    if level == 0 || data.len() >= u32::MAX as usize {
        write_stored(&mut bits, data, last);
        bits.align();
        return;
    }
    let e = effort(level);
    let mut matcher = Matcher::new();
    let mut tokens: Vec<Token> = Vec::with_capacity(BLOCK_TOKENS + 2);
    let mut block_start = 0usize;
    let mut pos = 0usize;
    // Lazy matching: the match found at the previous position, not emitted yet.
    let mut pending: Option<(usize, usize)> = None;
    while pos < data.len() {
        let (len, dist) = if e.lazy_matching {
            let better_than = pending.map_or(0, |(l, _)| l);
            if better_than >= e.lazy {
                (0, 0)
            } else {
                matcher.longest(data, pos, better_than, &e)
            }
        } else {
            matcher.longest(data, pos, 0, &e)
        };
        matcher.insert(data, pos);
        let step = if !e.lazy_matching {
            if len >= MIN_MATCH {
                tokens.push(match_token(len, dist));
                len
            } else {
                tokens.push(Token::from(data[pos]));
                1
            }
        } else if let Some((plen, pdist)) = pending {
            if len > plen {
                // The match one byte later is longer: the previous byte goes
                // out as a literal and this match waits in turn.
                tokens.push(Token::from(data[pos - 1]));
                pending = Some((len, dist));
                1
            } else {
                // The previous match wins; it started one byte back.
                tokens.push(match_token(plen, pdist));
                pending = None;
                plen - 1
            }
        } else if len >= MIN_MATCH {
            pending = Some((len, dist));
            1
        } else {
            tokens.push(Token::from(data[pos]));
            1
        };
        // Index the positions a match skips, so later data can refer to them.
        for p in pos + 1..pos + step {
            matcher.insert(data, p);
        }
        pos += step;
        if pending.is_none() && tokens.len() >= BLOCK_TOKENS {
            write_block(&mut bits, &tokens, &data[block_start..pos], false);
            tokens.clear();
            block_start = pos;
        }
    }
    if let Some((plen, pdist)) = pending {
        // The input ended while a match waited for its look-ahead.
        tokens.push(match_token(plen, pdist));
    }
    write_block(&mut bits, &tokens, &data[block_start..], last);
    if !last {
        write_stored(&mut bits, &[], false);
    }
    bits.align();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::zlib_decompress;

    fn round_trip(data: &[u8]) {
        for level in 0..=9 {
            let z = zlib_compress(data, level);
            assert_eq!((u16::from(z[0]) * 256 + u16::from(z[1])) % 31, 0);
            let back = zlib_decompress(&z, data.len());
            assert_eq!(back.as_deref().ok(), Some(data), "level {level}");
        }
    }

    /// A small deterministic generator (xorshift), so the tests need no crate.
    fn noise(n: usize, seed: u64) -> Vec<u8> {
        let mut s = seed | 1;
        (0..n)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                (s >> 24) as u8
            })
            .collect()
    }

    #[test]
    fn empty_and_tiny_inputs_round_trip() {
        round_trip(&[]);
        round_trip(&[7]);
        round_trip(&[1, 2]);
        round_trip(b"abc");
        round_trip(b"aaaa");
    }

    #[test]
    fn runs_text_and_noise_round_trip() {
        round_trip(&vec![0u8; 200_000]);
        let text = b"the quick brown fox jumps over the lazy dog; ".repeat(3000);
        round_trip(&text);
        round_trip(&noise(100_000, 7));
        // Repeats farther apart than the window, and right at its edge.
        let mut far = noise(40_000, 3);
        far.extend_from_slice(&noise(40_000, 3));
        round_trip(&far);
        let mut edge = noise(WINDOW, 5);
        edge.extend_from_slice(&edge.clone()[..1000]);
        round_trip(&edge);
    }

    #[test]
    fn repetitive_data_shrinks_and_noise_does_not_grow_much() {
        let text = b"the quick brown fox jumps over the lazy dog; ".repeat(3000);
        assert!(zlib_compress(&text, 6).len() < text.len() / 50);
        let random = noise(100_000, 11);
        // Stored blocks bound the growth: 5 bytes per 64 KiB, plus framing.
        assert!(zlib_compress(&random, 6).len() <= random.len() + 64);
    }

    #[test]
    fn length_and_distance_codes_match_the_tables() {
        for len in MIN_MATCH..=MAX_MATCH {
            let i = len_index(len);
            let base = usize::from(LEN_BASE[i]);
            assert!(len >= base && len - base < 1 << LEN_EXTRA[i], "len {len}");
        }
        for dist in 1..=WINDOW {
            let i = dist_index(dist);
            let base = usize::from(DIST_BASE[i]);
            assert!(
                dist >= base && dist - base < 1 << DIST_EXTRA[i],
                "dist {dist}"
            );
        }
    }

    #[test]
    fn code_lengths_respect_the_limit_and_are_complete() {
        // Fibonacci frequencies give the deepest unbounded tree.
        let mut freqs = vec![1u32, 1];
        while freqs.len() < 30 {
            let n = freqs[freqs.len() - 1] + freqs[freqs.len() - 2];
            freqs.push(n);
        }
        for limit in [7u32, 15] {
            let lengths = code_lengths(&freqs, limit);
            assert!(lengths.iter().all(|l| u32::from(*l) <= limit && *l > 0));
            let kraft: f64 = lengths.iter().map(|l| 0.5f64.powi(i32::from(*l))).sum();
            assert!((kraft - 1.0).abs() < 1e-12, "limit {limit}: {kraft}");
        }
    }

    #[test]
    fn adler_matches_known_values() {
        assert_eq!(adler32(b""), 1);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }
}
