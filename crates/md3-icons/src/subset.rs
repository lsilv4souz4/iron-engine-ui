//! TrueType subsetter for the Material Symbols fonts (no external crates).
//!
//! Keeps only the glyphs an app uses, so the app embeds a few hundred KB
//! instead of the whole 9–15 MB variable font. The engine maps symbol names
//! to codepoints through [`crate::find_symbol`] and renders the font's
//! default instance (no variation coordinates), so the subset is a *static*
//! TrueType font:
//!
//! - kept and rewritten: `cmap` (formats 4 and 12 with only the requested
//!   codepoints), `glyf`/`loca` (kept glyphs plus composite components,
//!   renumbered, long offsets), `hmtx`/`hhea`, `maxp`, `head`, `post`
//!   (version 3, no glyph names), `OS/2` (first/last char index);
//! - copied unchanged: `name` (copyright and license notices are preserved,
//!   Apache-2.0), `cvt `, `fpgm`, `prep`, `gasp` (hinting);
//! - dropped: variation tables (`fvar`, `gvar`, `avar`, `HVAR`, `MVAR`,
//!   `STAT`, `cvar`), `GSUB` (name ligatures are not used: names resolve to
//!   codepoints in the catalog), `GDEF`, `GPOS`, `DSIG` and device tables.
//!
//! The default-instance outline of every kept glyph is byte-identical to the
//! full font (only composite component ids are renumbered). CFF (`OTTO`)
//! fonts are rejected.

use std::collections::BTreeMap;
use std::fmt;

/// Error while reading or subsetting a font.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SubsetError {
    /// The font data is truncated or inconsistent.
    Malformed(&'static str),
    /// The font uses a feature this subsetter does not handle.
    Unsupported(&'static str),
}

impl fmt::Display for SubsetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed(what) => write!(f, "malformed font: {what}"),
            Self::Unsupported(what) => write!(f, "unsupported font: {what}"),
        }
    }
}

impl std::error::Error for SubsetError {}

type Result<T> = std::result::Result<T, SubsetError>;

fn bytes<const N: usize>(d: &[u8], o: usize) -> Result<[u8; N]> {
    d.get(o..o.saturating_add(N))
        .and_then(|b| <[u8; N]>::try_from(b).ok())
        .ok_or(SubsetError::Malformed("read outside the table"))
}
fn u16_at(d: &[u8], o: usize) -> Result<u16> {
    bytes::<2>(d, o).map(u16::from_be_bytes)
}
fn i16_at(d: &[u8], o: usize) -> Result<i16> {
    bytes::<2>(d, o).map(i16::from_be_bytes)
}
fn u32_at(d: &[u8], o: usize) -> Result<u32> {
    bytes::<4>(d, o).map(u32::from_be_bytes)
}
fn put16(d: &mut [u8], o: usize, v: u16) -> Result<()> {
    d.get_mut(o..o.saturating_add(2))
        .ok_or(SubsetError::Malformed("write outside the table"))?
        .copy_from_slice(&v.to_be_bytes());
    Ok(())
}
fn put32(d: &mut [u8], o: usize, v: u32) -> Result<()> {
    d.get_mut(o..o.saturating_add(4))
        .ok_or(SubsetError::Malformed("write outside the table"))?
        .copy_from_slice(&v.to_be_bytes());
    Ok(())
}

/// A parsed TrueType font (read-only view over its bytes).
#[derive(Debug, Clone)]
pub struct SfntFont<'a> {
    data: &'a [u8],
    tables: BTreeMap<[u8; 4], &'a [u8]>,
    num_glyphs: u16,
    long_loca: bool,
    num_h_metrics: u16,
}

impl<'a> SfntFont<'a> {
    /// Parses the table directory of a TrueType (`glyf`) font.
    pub fn parse(data: &'a [u8]) -> Result<Self> {
        let version = u32_at(data, 0)?;
        if version == 0x4F54_544F {
            return Err(SubsetError::Unsupported("CFF (OTTO)"));
        }
        if version != 0x0001_0000 && version != 0x7472_7565 {
            return Err(SubsetError::Malformed("assinatura sfnt"));
        }
        let count = usize::from(u16_at(data, 4)?);
        let mut tables = BTreeMap::new();
        for i in 0..count {
            let rec = 12 + 16 * i;
            let tag = bytes::<4>(data, rec)?;
            let off = u32_at(data, rec + 8)? as usize;
            let len = u32_at(data, rec + 12)? as usize;
            let slice = data
                .get(off..off.saturating_add(len))
                .ok_or(SubsetError::Malformed("table outside the file"))?;
            tables.insert(tag, slice);
        }
        let mut font = Self {
            data,
            tables,
            num_glyphs: 0,
            long_loca: false,
            num_h_metrics: 0,
        };
        font.num_glyphs = u16_at(font.required(b"maxp")?, 4)?;
        font.long_loca = i16_at(font.required(b"head")?, 50)? != 0;
        font.num_h_metrics = u16_at(font.required(b"hhea")?, 34)?;
        if font.num_h_metrics == 0 {
            return Err(SubsetError::Malformed("hhea without metrics"));
        }
        for tag in [b"glyf", b"loca", b"hmtx", b"cmap"] {
            font.required(tag)?;
        }
        Ok(font)
    }

    /// The whole font file.
    pub fn data(&self) -> &'a [u8] {
        self.data
    }

    /// A table by tag, if present.
    pub fn table(&self, tag: &[u8; 4]) -> Option<&'a [u8]> {
        self.tables.get(tag).copied()
    }

    /// Tags of all tables, sorted.
    pub fn table_tags(&self) -> Vec<[u8; 4]> {
        self.tables.keys().copied().collect()
    }

    fn required(&self, tag: &[u8; 4]) -> Result<&'a [u8]> {
        self.table(tag)
            .ok_or(SubsetError::Malformed("required table missing"))
    }

    /// Number of glyphs (`maxp`).
    pub fn num_glyphs(&self) -> u16 {
        self.num_glyphs
    }

    /// Glyph id of `codepoint` through `cmap` (0 = not mapped).
    pub fn glyph_id(&self, codepoint: char) -> Result<u16> {
        let cmap = self.required(b"cmap")?;
        let count = usize::from(u16_at(cmap, 2)?);
        let mut best: Option<(u8, usize)> = None;
        for i in 0..count {
            let rec = 4 + 8 * i;
            let platform = u16_at(cmap, rec)?;
            let encoding = u16_at(cmap, rec + 2)?;
            let off = u32_at(cmap, rec + 4)? as usize;
            let format = u16_at(cmap, off)?;
            let rank = match (platform, encoding, format) {
                (3, 10, 12) | (0, 4, 12) | (0, 6, 12) => 3,
                (3, 1, 4) | (0, 3, 4) => 2,
                (0, _, 4) => 1,
                _ => continue,
            };
            if best.is_none_or(|(r, _)| rank > r) {
                best = Some((rank, off));
            }
        }
        let (_, off) = best.ok_or(SubsetError::Unsupported("cmap without format 4 or 12"))?;
        let sub = cmap
            .get(off..)
            .ok_or(SubsetError::Malformed("subtabela cmap"))?;
        let cp = u32::from(codepoint);
        if u16_at(sub, 0)? == 12 {
            let groups = u32_at(sub, 12)? as usize;
            for g in 0..groups {
                let at = 16 + 12 * g;
                let (start, end) = (u32_at(sub, at)?, u32_at(sub, at + 4)?);
                if (start..=end).contains(&cp) {
                    let gid = u32_at(sub, at + 8)?.saturating_add(cp - start);
                    return Ok(u16::try_from(gid).unwrap_or(0));
                }
            }
            return Ok(0);
        }
        let Ok(cp) = u16::try_from(cp) else {
            return Ok(0);
        };
        let seg2 = usize::from(u16_at(sub, 6)?);
        for s in (0..seg2).step_by(2) {
            let end = u16_at(sub, 14 + s)?;
            if end < cp {
                continue;
            }
            let start = u16_at(sub, 16 + seg2 + s)?;
            if start > cp {
                return Ok(0);
            }
            let delta = u16_at(sub, 16 + 2 * seg2 + s)?;
            let ro_at = 16 + 3 * seg2 + s;
            let ro = usize::from(u16_at(sub, ro_at)?);
            if ro == 0 {
                return Ok(cp.wrapping_add(delta));
            }
            let g = u16_at(sub, ro_at + ro + 2 * usize::from(cp - start))?;
            return Ok(if g == 0 { 0 } else { g.wrapping_add(delta) });
        }
        Ok(0)
    }

    /// Raw `glyf` record of a glyph (empty for glyphs without outline).
    pub fn glyph_bytes(&self, gid: u16) -> Result<&'a [u8]> {
        if gid >= self.num_glyphs {
            return Err(SubsetError::Malformed("glyph id out of range"));
        }
        let loca = self.required(b"loca")?;
        let i = usize::from(gid);
        let (a, b) = if self.long_loca {
            (
                u32_at(loca, 4 * i)? as usize,
                u32_at(loca, 4 * i + 4)? as usize,
            )
        } else {
            (
                usize::from(u16_at(loca, 2 * i)?) * 2,
                usize::from(u16_at(loca, 2 * i + 2)?) * 2,
            )
        };
        self.required(b"glyf")?
            .get(a..b)
            .ok_or(SubsetError::Malformed("loca outside glyf"))
    }

    /// Advance width and left side bearing of a glyph (`hmtx`).
    pub fn h_metrics(&self, gid: u16) -> Result<(u16, i16)> {
        let hmtx = self.required(b"hmtx")?;
        let n = self.num_h_metrics;
        let advance = u16_at(hmtx, 4 * usize::from(gid.min(n - 1)))?;
        let lsb = if gid < n {
            i16_at(hmtx, 4 * usize::from(gid) + 2)?
        } else {
            i16_at(hmtx, 4 * usize::from(n) + 2 * usize::from(gid - n))?
        };
        Ok((advance, lsb))
    }
}

/// Offsets (inside the glyph record) of each component glyph id of a
/// composite glyph; empty for simple glyphs.
fn component_offsets(glyph: &[u8]) -> Result<Vec<usize>> {
    if glyph.is_empty() || i16_at(glyph, 0)? >= 0 {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let mut p = 10;
    loop {
        let flags = u16_at(glyph, p)?;
        out.push(p + 2);
        p += 4;
        p += if flags & 0x0001 != 0 { 4 } else { 2 };
        if flags & 0x0008 != 0 {
            p += 2;
        } else if flags & 0x0040 != 0 {
            p += 4;
        } else if flags & 0x0080 != 0 {
            p += 8;
        }
        if flags & 0x0020 == 0 {
            return Ok(out);
        }
    }
}

/// Outcome of [`subset_font`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Subset {
    /// The subset font file.
    pub font: Vec<u8>,
    /// Glyphs in the subset (including `.notdef` and composite components).
    pub glyphs: usize,
    /// Requested codepoints the font does not map (left out of the subset).
    pub missing: Vec<char>,
}

const KEEP_AS_IS: [&[u8; 4]; 5] = [b"name", b"cvt ", b"fpgm", b"prep", b"gasp"];

/// Builds a static TrueType font with only the glyphs of `codepoints`
/// (plus `.notdef`), see the module documentation.
pub fn subset_font(data: &[u8], codepoints: &[char]) -> Result<Subset> {
    let font = SfntFont::parse(data)?;
    let mut mapped: BTreeMap<char, u16> = BTreeMap::new();
    let mut missing = Vec::new();
    for &cp in codepoints {
        match font.glyph_id(cp)? {
            0 => missing.push(cp),
            gid => {
                mapped.insert(cp, gid);
            }
        }
    }
    missing.sort_unstable();
    missing.dedup();
    // Closure over composite components.
    // `.notdef` (0) goes on the stack like the others: if it is composite,
    // its components must be kept too.
    let mut keep: std::collections::BTreeSet<u16> = std::collections::BTreeSet::new();
    let mut stack: Vec<u16> = std::iter::once(0).chain(mapped.values().copied()).collect();
    while let Some(gid) = stack.pop() {
        if !keep.insert(gid) {
            continue;
        }
        let glyph = font.glyph_bytes(gid)?;
        for at in component_offsets(glyph)? {
            let comp = u16_at(glyph, at)?;
            if !keep.contains(&comp) {
                stack.push(comp);
            }
        }
    }
    let old: Vec<u16> = keep.into_iter().collect();
    let remap: BTreeMap<u16, u16> = old
        .iter()
        .enumerate()
        .map(|(new, &o)| (o, u16::try_from(new).unwrap_or(u16::MAX)))
        .collect();
    let count = u16::try_from(old.len()).map_err(|_| SubsetError::Malformed("glifos demais"))?;

    // glyf + loca (long offsets, 4-byte aligned glyphs) + hmtx.
    let mut glyf = Vec::new();
    let mut loca = Vec::with_capacity(4 * (old.len() + 1));
    let mut hmtx = Vec::with_capacity(4 * old.len());
    for &gid in &old {
        loca.extend_from_slice(&u32::try_from(glyf.len()).unwrap_or(0).to_be_bytes());
        let mut glyph = font.glyph_bytes(gid)?.to_vec();
        for at in component_offsets(&glyph)? {
            let comp = u16_at(&glyph, at)?;
            let new = remap.get(&comp).copied().unwrap_or(0);
            put16(&mut glyph, at, new)?;
        }
        glyf.extend_from_slice(&glyph);
        while glyf.len() % 4 != 0 {
            glyf.push(0);
        }
        let (advance, lsb) = font.h_metrics(gid)?;
        hmtx.extend_from_slice(&advance.to_be_bytes());
        hmtx.extend_from_slice(&lsb.to_be_bytes());
    }
    loca.extend_from_slice(&u32::try_from(glyf.len()).unwrap_or(0).to_be_bytes());

    let new_map: Vec<(u32, u16)> = mapped
        .iter()
        .map(|(&cp, gid)| (u32::from(cp), remap.get(gid).copied().unwrap_or(0)))
        .collect();

    let mut out: BTreeMap<[u8; 4], Vec<u8>> = BTreeMap::new();
    let mut head = font.required(b"head")?.to_vec();
    put32(&mut head, 8, 0)?;
    put16(&mut head, 50, 1)?;
    out.insert(*b"head", head);
    let mut hhea = font.required(b"hhea")?.to_vec();
    put16(&mut hhea, 34, count)?;
    out.insert(*b"hhea", hhea);
    let mut maxp = font.required(b"maxp")?.to_vec();
    put16(&mut maxp, 4, count)?;
    out.insert(*b"maxp", maxp);
    out.insert(*b"glyf", glyf);
    out.insert(*b"loca", loca);
    out.insert(*b"hmtx", hmtx);
    out.insert(*b"cmap", build_cmap(&new_map)?);
    if let Some(post) = font.table(b"post") {
        let mut post = post
            .get(..32)
            .ok_or(SubsetError::Malformed("post curta"))?
            .to_vec();
        put32(&mut post, 0, 0x0003_0000)?;
        out.insert(*b"post", post);
    }
    if let Some(os2) = font.table(b"OS/2") {
        let mut os2 = os2.to_vec();
        let first = new_map.first().map_or(0, |m| m.0.min(0xFFFF));
        let last = new_map.last().map_or(0, |m| m.0.min(0xFFFF));
        if os2.len() >= 68 {
            put16(&mut os2, 64, u16::try_from(first).unwrap_or(0xFFFF))?;
            put16(&mut os2, 66, u16::try_from(last).unwrap_or(0xFFFF))?;
        }
        out.insert(*b"OS/2", os2);
    }
    for tag in KEEP_AS_IS {
        if let Some(t) = font.table(tag) {
            out.insert(*tag, t.to_vec());
        }
    }
    Ok(Subset {
        font: write_sfnt(&out)?,
        glyphs: old.len(),
        missing,
    })
}

/// Runs of consecutive codepoints mapped to consecutive glyphs:
/// `(first codepoint, last codepoint, first glyph)`.
fn runs(map: &[(u32, u16)]) -> Vec<(u32, u32, u16)> {
    let mut out: Vec<(u32, u32, u16)> = Vec::new();
    for &(cp, g) in map {
        if let Some(last) = out.last_mut() {
            let next_g = u32::from(last.2) + (last.1 - last.0) + 1;
            if cp == last.1 + 1 && u32::from(g) == next_g {
                last.1 = cp;
                continue;
            }
        }
        out.push((cp, cp, g));
    }
    out
}

/// `cmap` with a (3,1) format 4 subtable (BMP) and a (3,10) format 12 one.
/// Consecutive codepoints with consecutive glyphs share one segment/group.
fn build_cmap(map: &[(u32, u16)]) -> Result<Vec<u8>> {
    let bmp: Vec<(u16, u16)> = map
        .iter()
        .filter_map(|&(cp, g)| {
            u16::try_from(cp)
                .ok()
                .filter(|c| *c != 0xFFFF)
                .map(|c| (c, g))
        })
        .collect();
    let bmp_runs: Vec<(u16, u16, u16)> = runs(
        &bmp.iter()
            .map(|&(c, g)| (u32::from(c), g))
            .collect::<Vec<_>>(),
    )
    .into_iter()
    .filter_map(|(a, b, g)| Some((u16::try_from(a).ok()?, u16::try_from(b).ok()?, g)))
    .collect();
    // Format 4: one idDelta segment per run, then the 0xFFFF segment.
    let seg = bmp_runs.len() + 1;
    let too_big = || SubsetError::Unsupported("cmap formato 4 grande demais");
    let seg2 = u16::try_from(seg * 2).map_err(|_| too_big())?;
    let len4 = u16::try_from(16 + 8 * seg).map_err(|_| too_big())?;
    let mut pow = 1_u16;
    let mut sel = 0_u16;
    while usize::from(pow) * 2 <= seg {
        pow *= 2;
        sel += 1;
    }
    let mut f4 = Vec::with_capacity(usize::from(len4));
    for v in [4, len4, 0, seg2, pow * 2, sel, seg2.saturating_sub(pow * 2)] {
        f4.extend_from_slice(&v.to_be_bytes());
    }
    for &(_, last, _) in &bmp_runs {
        f4.extend_from_slice(&last.to_be_bytes());
    }
    f4.extend_from_slice(&0xFFFF_u16.to_be_bytes());
    f4.extend_from_slice(&0_u16.to_be_bytes());
    for &(first, _, _) in &bmp_runs {
        f4.extend_from_slice(&first.to_be_bytes());
    }
    f4.extend_from_slice(&0xFFFF_u16.to_be_bytes());
    for &(first, _, g) in &bmp_runs {
        f4.extend_from_slice(&g.wrapping_sub(first).to_be_bytes());
    }
    f4.extend_from_slice(&1_u16.to_be_bytes());
    for _ in 0..seg {
        f4.extend_from_slice(&0_u16.to_be_bytes());
    }
    let groups = runs(map);
    let mut f12 = Vec::with_capacity(16 + 12 * groups.len());
    let len12 = u32::try_from(16 + 12 * groups.len()).unwrap_or(u32::MAX);
    f12.extend_from_slice(&12_u16.to_be_bytes());
    f12.extend_from_slice(&0_u16.to_be_bytes());
    f12.extend_from_slice(&len12.to_be_bytes());
    f12.extend_from_slice(&0_u32.to_be_bytes());
    f12.extend_from_slice(&u32::try_from(groups.len()).unwrap_or(0).to_be_bytes());
    for &(first, last, g) in &groups {
        f12.extend_from_slice(&first.to_be_bytes());
        f12.extend_from_slice(&last.to_be_bytes());
        f12.extend_from_slice(&u32::from(g).to_be_bytes());
    }
    let mut cmap = Vec::with_capacity(20 + f4.len() + f12.len());
    for v in [0_u16, 2, 3, 1] {
        cmap.extend_from_slice(&v.to_be_bytes());
    }
    cmap.extend_from_slice(&20_u32.to_be_bytes());
    for v in [3_u16, 10] {
        cmap.extend_from_slice(&v.to_be_bytes());
    }
    cmap.extend_from_slice(&u32::try_from(20 + f4.len()).unwrap_or(0).to_be_bytes());
    cmap.extend_from_slice(&f4);
    cmap.extend_from_slice(&f12);
    Ok(cmap)
}

fn checksum(data: &[u8]) -> u32 {
    data.chunks(4).fold(0_u32, |sum, chunk| {
        let mut word = [0_u8; 4];
        for (w, b) in word.iter_mut().zip(chunk) {
            *w = *b;
        }
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

fn write_sfnt(tables: &BTreeMap<[u8; 4], Vec<u8>>) -> Result<Vec<u8>> {
    let n = u16::try_from(tables.len()).map_err(|_| SubsetError::Malformed("tabelas"))?;
    let mut pow = 1_u16;
    let mut sel = 0_u16;
    while pow * 2 <= n {
        pow *= 2;
        sel += 1;
    }
    let mut out = Vec::new();
    out.extend_from_slice(&0x0001_0000_u32.to_be_bytes());
    for v in [n, pow * 16, sel, n * 16 - pow * 16] {
        out.extend_from_slice(&v.to_be_bytes());
    }
    let mut offset = 12 + 16 * usize::from(n);
    let mut head_at = None;
    for (tag, data) in tables {
        out.extend_from_slice(tag);
        out.extend_from_slice(&checksum(data).to_be_bytes());
        out.extend_from_slice(&u32::try_from(offset).unwrap_or(0).to_be_bytes());
        out.extend_from_slice(&u32::try_from(data.len()).unwrap_or(0).to_be_bytes());
        if tag == b"head" {
            head_at = Some(offset);
        }
        offset += data.len().div_ceil(4) * 4;
    }
    for data in tables.values() {
        out.extend_from_slice(data);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }
    if let Some(at) = head_at {
        let adjust = 0xB1B0_AFBA_u32.wrapping_sub(checksum(&out));
        put32(&mut out, at + 8, adjust)?;
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn runs_merge_consecutive_codepoints_and_glyphs() {
        let map = [(0x41, 1), (0x42, 2), (0x43, 3), (0x45, 4), (0x46, 9)];
        assert_eq!(
            runs(&map),
            vec![(0x41, 0x43, 1), (0x45, 0x45, 4), (0x46, 0x46, 9)]
        );
    }

    #[test]
    fn large_bmp_subset_is_compact_or_rejected() {
        // Before the fix, 9,000 segments overflowed the 16-bit length field
        // of format 4 and the table came out silently corrupted.
        let map: Vec<(u32, u16)> = (0..9000_u16)
            .map(|i| (0x100 + u32::from(i), 1 + i))
            .collect();
        assert!(build_cmap(&map).unwrap().len() < 100);
        let spread: Vec<(u32, u16)> = (0..9000_u16)
            .map(|i| (0x100 + 2 * u32::from(i), 1 + i))
            .collect();
        assert!(build_cmap(&spread).is_err());
    }

    fn words(words: &[u16]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_be_bytes()).collect()
    }

    /// A `cmap` with the given (platform, encoding, subtable) records.
    fn cmap(subtables: &[(u16, u16, Vec<u8>)]) -> Vec<u8> {
        let count = u16::try_from(subtables.len()).unwrap();
        let mut out = words(&[0, count]);
        let mut offset = 4 + 8 * count;
        for (platform, encoding, sub) in subtables {
            out.extend(words(&[*platform, *encoding, 0, offset]));
            offset += u16::try_from(sub.len()).unwrap();
        }
        for (_, _, sub) in subtables {
            out.extend(sub);
        }
        out
    }

    /// Format 12: 'A'..='E' from glyph 20, U+1F600 is glyph 40 and U+1F700
    /// points past the last possible glyph.
    fn groups() -> Vec<u8> {
        words(&[
            12, 0, 0, 52, 0, 0, 0, 3, //
            0, 0x41, 0, 0x45, 0, 20, //
            1, 0xF600, 1, 0xF600, 0, 40, //
            1, 0xF700, 1, 0xF700, 1, 0,
        ])
    }

    /// Format 4: '0'..='1' by delta from glyph 2; 'A'..='C' through the glyph
    /// list 5, 0, 7 plus 10.
    fn segments() -> Vec<u8> {
        words(&[
            4, 46, 0, 6, 4, 1, 2, //
            0x31, 0x43, 0xFFFF, 0, // last of each segment
            0x30, 0x41, 0xFFFF, // first
            0xFFD2, 10, 1, // delta
            0, 4, 0, // offset into the list
            5, 0, 7,
        ])
    }

    /// Format 4 with only 'A', as glyph `glyph`.
    fn only_a(glyph: u16) -> Vec<u8> {
        let delta = glyph.wrapping_sub(0x41);
        words(&[
            4, 32, 0, 4, 4, 1, 0, 0x41, 0xFFFF, 0, 0x41, 0xFFFF, delta, 1, 0, 0,
        ])
    }

    type Tables = BTreeMap<[u8; 4], Vec<u8>>;

    /// A font of four glyphs: `.notdef` (4 bytes), a composite of glyph 3
    /// (18 bytes), one without outline and a simple one (6 bytes).
    fn tables(long_loca: bool) -> Tables {
        let mut head = vec![0; 54];
        head[51] = u8::from(long_loca);
        let mut hhea = vec![0; 36];
        hhea[35] = 2;
        let mut glyf = words(&[0, 1]);
        glyf.extend(words(&[0xFFFF, 0, 0, 0, 0, 0x0001, 3, 0, 0]));
        glyf.extend(words(&[1, 2, 3]));
        let loca = if long_loca {
            words(&[0, 0, 0, 4, 0, 22, 0, 22, 0, 28])
        } else {
            words(&[0, 2, 11, 11, 14])
        };
        BTreeMap::from([
            (*b"head", head),
            (*b"hhea", hhea),
            (*b"maxp", words(&[0, 0, 4])),
            (*b"glyf", glyf),
            (*b"loca", loca),
            (*b"hmtx", words(&[500, 0xFFF6, 600, 20, 30, 0xFFD8])),
            (*b"cmap", cmap(&[(3, 1, only_a(1))])),
        ])
    }

    fn with_cmap(cmap: Vec<u8>) -> Vec<u8> {
        let mut tables = tables(false);
        tables.insert(*b"cmap", cmap);
        write_sfnt(&tables).unwrap()
    }

    #[test]
    fn numbers_are_read_big_endian_at_their_offset() {
        let data = [0x12, 0x34, 0xFF, 0xFE, 0x56];
        assert_eq!(u16_at(&data, 1), Ok(0x34FF));
        assert_eq!(i16_at(&data, 2), Ok(-2));
        assert_eq!(u32_at(&data, 1), Ok(0x34FF_FE56));
        for offset in [4, 5, usize::MAX] {
            assert!(u16_at(&data, offset).is_err(), "{offset}");
        }
        assert!(u32_at(&data, 2).is_err());
    }

    #[test]
    fn numbers_are_written_big_endian_at_their_offset() {
        let mut data = [9; 7];
        put16(&mut data, 1, 0x1234).unwrap();
        put32(&mut data, 3, 0x5678_9ABC).unwrap();
        assert_eq!(data, [9, 0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC]);
        assert!(put16(&mut data, 6, 0).is_err());
        assert!(put32(&mut data, 4, 0).is_err());
        assert_eq!(data[6], 0xBC, "a refused write changes nothing");
    }

    #[test]
    fn a_font_is_read_through_its_table_directory() {
        let data = write_sfnt(&tables(false)).unwrap();
        let font = SfntFont::parse(&data).unwrap();
        assert_eq!(font.num_glyphs(), 4);
        assert_eq!(font.data(), data);
        assert_eq!(font.table(b"maxp"), Some(&[0, 0, 0, 0, 0, 4][..]));
        assert_eq!(font.table(b"post"), None);
        assert_eq!(
            font.table_tags(),
            [b"cmap", b"glyf", b"head", b"hhea", b"hmtx", b"loca", b"maxp"].map(|t| *t)
        );
        // The older Apple signature is accepted too.
        let mut apple = data.clone();
        apple[..4].copy_from_slice(b"true");
        assert!(SfntFont::parse(&apple).is_ok());
    }

    #[test]
    fn a_font_that_cannot_be_read_says_why() {
        let good = write_sfnt(&tables(false)).unwrap();
        let mut odd = good.clone();
        odd[3] = 7;
        assert!(matches!(
            SfntFont::parse(&odd),
            Err(SubsetError::Malformed(_))
        ));
        assert_eq!(
            SfntFont::parse(b"OTTO").err().map(|e| e.to_string()),
            Some("unsupported font: CFF (OTTO)".to_owned())
        );
        // A table that runs past the end of the file.
        assert_eq!(
            SfntFont::parse(&good[..good.len() - 4])
                .err()
                .map(|e| e.to_string()),
            Some("malformed font: table outside the file".to_owned())
        );
        for tag in tables(false).keys() {
            let mut fewer = tables(false);
            fewer.remove(tag);
            let data = write_sfnt(&fewer).unwrap();
            assert!(SfntFont::parse(&data).is_err(), "{tag:?}");
        }
        let mut unmeasured = tables(false);
        unmeasured.insert(*b"hhea", vec![0; 36]);
        assert!(SfntFont::parse(&write_sfnt(&unmeasured).unwrap()).is_err());
    }

    #[test]
    fn a_segment_table_maps_by_delta_or_through_its_glyph_list() {
        let data = with_cmap(cmap(&[(3, 1, segments())]));
        let font = SfntFont::parse(&data).unwrap();
        for (c, glyph) in [
            ('0', 2),
            ('1', 3),
            ('A', 15),
            ('B', 0),
            ('C', 17),
            // Before, between and after the segments, and past 16 bits.
            ('/', 0),
            ('2', 0),
            ('@', 0),
            ('D', 0),
            ('\u{1F600}', 0),
        ] {
            assert_eq!(font.glyph_id(c), Ok(glyph), "{c:?}");
        }
    }

    #[test]
    fn a_group_table_maps_codepoints_past_16_bits() {
        let data = with_cmap(cmap(&[(3, 10, groups())]));
        let font = SfntFont::parse(&data).unwrap();
        for (c, glyph) in [
            ('@', 0),
            ('A', 20),
            ('C', 22),
            ('E', 24),
            ('F', 0),
            ('\u{1F600}', 40),
            ('\u{1F601}', 0),
            ('\u{1F700}', 0),
        ] {
            assert_eq!(font.glyph_id(c), Ok(glyph), "{c:?}");
        }
    }

    #[test]
    fn the_most_complete_character_table_wins_in_any_order() {
        let glyph_a = |records: &[(u16, u16, Vec<u8>)]| {
            let data = with_cmap(cmap(records));
            SfntFont::parse(&data).unwrap().glyph_id('A')
        };
        // 1: old Unicode; 2: 16 bits; 3: all of Unicode.
        for (weak, strong) in [
            ((0, 0, only_a(7)), (3, 1, only_a(9))),
            ((0, 0, only_a(7)), (0, 3, only_a(9))),
            ((3, 1, only_a(7)), (3, 10, groups())),
            ((0, 3, only_a(7)), (0, 4, groups())),
            ((0, 3, only_a(7)), (0, 6, groups())),
        ] {
            let want = if strong.2 == groups() { 20 } else { 9 };
            let records = [weak, strong];
            assert_eq!(glyph_a(&records), Ok(want));
            let [weak, strong] = records;
            assert_eq!(glyph_a(&[strong, weak]), Ok(want));
        }
        // Between equals, the first one.
        assert_eq!(glyph_a(&[(0, 3, only_a(7)), (3, 1, only_a(9))]), Ok(7));
        // A Macintosh table alone cannot be used.
        assert!(matches!(
            glyph_a(&[(1, 0, only_a(7))]),
            Err(SubsetError::Unsupported(_))
        ));
    }

    #[test]
    fn a_glyph_is_found_by_short_or_long_offsets() {
        for long in [false, true] {
            let tables = tables(long);
            let data = write_sfnt(&tables).unwrap();
            let font = SfntFont::parse(&data).unwrap();
            let glyf = &tables[b"glyf"];
            assert_eq!(font.glyph_bytes(0), Ok(&glyf[..4]), "long: {long}");
            assert_eq!(font.glyph_bytes(1), Ok(&glyf[4..22]), "long: {long}");
            assert_eq!(font.glyph_bytes(2), Ok(&[][..]), "long: {long}");
            assert_eq!(font.glyph_bytes(3), Ok(&glyf[22..28]), "long: {long}");
            assert_eq!(
                font.glyph_bytes(4),
                Err(SubsetError::Malformed("glyph id out of range"))
            );
        }
    }

    #[test]
    fn the_last_advance_is_shared_by_the_glyphs_after_it() {
        let data = write_sfnt(&tables(false)).unwrap();
        let font = SfntFont::parse(&data).unwrap();
        let metrics: Vec<_> = (0..4).map(|g| font.h_metrics(g).unwrap()).collect();
        assert_eq!(metrics, [(500, -10), (600, 20), (600, 30), (600, -40)]);
    }

    #[test]
    fn the_components_of_a_glyph_are_found_past_arguments_of_any_size() {
        let mut glyph = words(&[0xFFFF, 0, 0, 0, 0]);
        // Word arguments; byte arguments and one scale; words and two
        // scales; bytes and a matrix; the last one, plain.
        glyph.extend(words(&[0x0021, 1, 0, 0]));
        glyph.extend(words(&[0x0028, 2, 0, 0]));
        glyph.extend(words(&[0x0061, 3, 0, 0, 0, 0]));
        glyph.extend(words(&[0x00A0, 4, 0, 0, 0, 0, 0]));
        glyph.extend(words(&[0x0000, 5, 0]));
        assert_eq!(component_offsets(&glyph), Ok(vec![12, 20, 28, 40, 54]));
        // Cut before the last component.
        assert!(component_offsets(&glyph[..52]).is_err());
    }

    #[test]
    fn a_glyph_drawn_by_itself_has_no_components() {
        for contours in [0, 1, 300] {
            let glyph = words(&[contours, 0, 0, 0, 0, 0x0001, 3, 0, 0]);
            assert_eq!(component_offsets(&glyph), Ok(vec![]), "{contours}");
        }
        assert_eq!(component_offsets(&[]), Ok(vec![]));
    }

    #[test]
    fn the_character_table_is_written_in_both_formats() {
        let map = [(0x41, 1), (0x42, 2), (0x45, 7), (0x1_F600, 8)];
        let want = words(&[
            0, 2, 3, 1, 0, 20, 3, 10, 0, 60, //
            4, 40, 0, 6, 4, 1, 2, // three segments
            0x42, 0x45, 0xFFFF, 0, //
            0x41, 0x45, 0xFFFF, //
            0xFFC0, 0xFFC2, 1, //
            0, 0, 0, //
            12, 0, 0, 52, 0, 0, 0, 3, // three groups
            0, 0x41, 0, 0x42, 0, 1, //
            0, 0x45, 0, 0x45, 0, 7, //
            1, 0xF600, 1, 0xF600, 0, 8,
        ]);
        assert_eq!(build_cmap(&map), Ok(want));
    }

    #[test]
    fn the_search_fields_follow_the_number_of_segments() {
        // Every other codepoint, so each one is a segment.
        let fields = |count: u16| {
            let map: Vec<_> = (0..count).map(|i| (u32::from(2 * i), 1)).collect();
            let cmap = build_cmap(&map).unwrap();
            [26, 28, 30, 32].map(|at| u16_at(&cmap, at).unwrap())
        };
        // Twice the segments, the largest power of two in it, its log, the rest.
        assert_eq!(fields(0), [2, 2, 0, 0]);
        assert_eq!(fields(1), [4, 4, 1, 0]);
        assert_eq!(fields(3), [8, 8, 2, 0]);
        assert_eq!(fields(6), [14, 8, 2, 6]);
    }

    #[test]
    fn the_last_16_bit_codepoint_is_left_to_the_closing_segment() {
        let cmap = build_cmap(&[(0xFFFF, 3)]).unwrap();
        assert_eq!(u16_at(&cmap, 26), Ok(2), "one segment");
        let data = with_cmap(cmap);
        let font = SfntFont::parse(&data).unwrap();
        assert_eq!(font.glyph_id('\u{FFFF}'), Ok(3));
    }

    #[test]
    fn a_checksum_adds_big_endian_words_and_pads_the_last() {
        assert_eq!(checksum(&[0, 0, 1, 2, 3]), 0x0300_0102);
        assert_eq!(checksum(&[0xFF; 8]), 0xFFFF_FFFE);
        assert_eq!(checksum(&[]), 0);
    }

    #[test]
    fn a_font_file_lists_its_tables_aligned_to_four_bytes() {
        let tables = BTreeMap::from([
            (*b"aaaa", vec![1, 2, 3, 4, 5]),
            (*b"bbbb", vec![6]),
            (*b"cccc", vec![7, 8, 9, 10]),
        ]);
        let mut want = words(&[1, 0, 3, 32, 1, 16]);
        for (tag, sum, offset, len) in [
            (b"aaaa", 0x0602_0304_u32, 60, 5),
            (b"bbbb", 0x0600_0000, 68, 1),
            (b"cccc", 0x0708_090A, 72, 4),
        ] {
            want.extend(tag);
            want.extend(sum.to_be_bytes());
            want.extend(words(&[0, offset, 0, len]));
        }
        want.extend([1, 2, 3, 4, 5, 0, 0, 0, 6, 0, 0, 0, 7, 8, 9, 10]);
        assert_eq!(write_sfnt(&tables), Ok(want));
    }

    #[test]
    fn a_subset_keeps_components_and_renumbers_them() {
        let mut full = tables(false);
        full.insert(*b"post", vec![7; 40]);
        full.insert(*b"OS/2", vec![9; 70]);
        full.insert(*b"name", vec![1, 2, 3]);
        full.insert(*b"GSUB", vec![4]);
        let data = write_sfnt(&full).unwrap();
        let sub = subset_font(&data, &['A', 'z', 'A', 'z', 'b']).unwrap();
        assert_eq!(sub.missing, ['b', 'z']);
        assert_eq!(sub.glyphs, 3, ".notdef, the composite and its component");

        let font = SfntFont::parse(&sub.font).unwrap();
        assert_eq!(font.num_glyphs(), 3);
        assert_eq!(font.glyph_id('A'), Ok(1));
        // Glyph 3 of the full font is glyph 2 here.
        let composite = font.glyph_bytes(1).unwrap();
        assert_eq!(u16_at(composite, 12), Ok(2));
        assert_eq!(
            font.glyph_bytes(2).unwrap(),
            [0, 1, 0, 2, 0, 3, 0, 0],
            "the simple glyph, padded"
        );
        let metrics: Vec<_> = (0..3).map(|g| font.h_metrics(g).unwrap()).collect();
        assert_eq!(metrics, [(500, -10), (600, 20), (600, -40)]);

        // No glyph names; first and last codepoint; notices as they were.
        let post = font.table(b"post").unwrap();
        assert_eq!((post.len(), u32_at(post, 0)), (32, Ok(0x0003_0000)));
        let os2 = font.table(b"OS/2").unwrap();
        assert_eq!(os2[62..], [9, 9, 0, 0x41, 0, 0x41, 9, 9]);
        assert_eq!(font.table(b"name"), Some(&[1, 2, 3][..]));
        assert_eq!(font.table(b"GSUB"), None);
        assert_eq!(checksum(&sub.font), 0xB1B0_AFBA);
    }
}
