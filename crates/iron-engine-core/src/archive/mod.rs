//! In-house archive helpers: the CRC-32 shared with the PNG codec,
//! zlib/DEFLATE (encoder and decoder) and a ZIP writer.
//!
//! the ZIP writer compresses each entry with DEFLATE (method 8) and
//! stores it (method 0) when that is not smaller. The codecs moved here from
//! `image` so the archive needs no image feature; `image` re-exports them.

mod deflate;
mod inflate;

pub use deflate::zlib_compress;
pub use inflate::zlib_decompress;

/// An invalid zlib/DEFLATE stream, or one that inflates past its limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InflateError(pub &'static str);

impl std::fmt::Display for InflateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid DEFLATE data: {}", self.0)
    }
}

impl std::error::Error for InflateError {}

/// DEFLATE level of [`ZipWriter::add`] (zlib's default).
pub const ZIP_LEVEL: u8 = 6;
/// ZIP method: stored.
const STORED: u16 = 0;
/// ZIP method: DEFLATE.
const DEFLATED: u16 = 8;

// Filled in a `const` context, where `get_mut` is not available.
#[allow(clippy::indexing_slicing)]
const fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xedb8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        table[n] = c;
        n += 1;
    }
    table
}
static CRC_TABLE: [u32; 256] = crc_table();

/// CRC-32 (IEEE, as in PNG and ZIP) of `parts` taken in sequence.
pub fn crc32(parts: &[&[u8]]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for part in parts {
        for &byte in *part {
            let index = ((c ^ u32::from(byte)) & 0xff) as usize;
            c = CRC_TABLE.get(index).copied().unwrap_or(0) ^ (c >> 8);
        }
    }
    c ^ 0xffff_ffff
}

/// DOS date of 1980-01-01 (the ZIP epoch): archives are reproducible.
const DOS_DATE: u16 = (1 << 5) | 1;
/// General-purpose flag: names and comments are UTF-8.
const UTF8_NAMES: u16 = 1 << 11;

/// Size of a local file header before its name: [`ZipWriter`] writes no
/// extra field, so an entry's local header is this plus the name's bytes.
pub const LOCAL_HEADER_LEN: usize = 30;

/// How [`ZipWriter::add_segmented`] wrote an entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SegmentedEntry {
    /// Bytes of the entry's local file header, name included.
    pub local_header_len: usize,
    /// Compressed size of each segment, in order; `None` when the entry was
    /// stored (each segment then takes its own size).
    pub compressed_segments: Option<Vec<usize>>,
}

#[derive(Debug)]
struct Entry {
    name: Vec<u8>,
    crc: u32,
    method: u16,
    compressed: u32,
    size: u32,
    offset: u32,
}

/// Writes a ZIP archive. [`add`](Self::add) compresses each entry with
/// DEFLATE, and stores it instead when that is not smaller;
/// [`add_stored`](Self::add_stored) always stores.
///
/// ```
/// use iron_engine_core::archive::ZipWriter;
/// let mut zip = ZipWriter::new();
/// zip.add("hello.txt", b"hello");
/// let bytes = zip.finish();
/// assert_eq!(&bytes[..4], b"PK\x03\x04");
/// ```
#[derive(Debug)]
pub struct ZipWriter {
    out: Vec<u8>,
    entries: Vec<Entry>,
    level: u8,
}

impl Default for ZipWriter {
    fn default() -> Self {
        Self {
            out: Vec::new(),
            entries: Vec::new(),
            level: ZIP_LEVEL,
        }
    }
}

fn u32_of(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

fn u16_of(len: usize) -> u16 {
    u16::try_from(len).unwrap_or(u16::MAX)
}

impl ZipWriter {
    /// An empty archive.
    pub fn new() -> Self {
        Self::default()
    }

    /// The DEFLATE level of [`add`](Self::add) (0 stores, 1 is
    /// the fastest, 9 the smallest; default [`ZIP_LEVEL`]).
    pub fn with_level(mut self, level: u8) -> Self {
        self.level = level.min(9);
        self
    }

    /// Appends `data` as the entry `name` (a path with `/` separators),
    /// compressed with DEFLATE, or stored when that is not smaller.
    pub fn add(&mut self, name: &str, data: &[u8]) {
        if self.level > 0 {
            let mut packed = Vec::with_capacity(data.len() / 2 + 16);
            deflate::deflate_into(data, self.level, &mut packed);
            if packed.len() < data.len() {
                self.push(name, data, DEFLATED, &packed);
                return;
            }
        }
        self.push(name, data, STORED, data);
    }

    /// Appends `data` as the entry `name`, stored (no compression).
    pub fn add_stored(&mut self, name: &str, data: &[u8]) {
        self.push(name, data, STORED, data);
    }

    /// Appends `data` as the entry `name`, cut into segments of
    /// `segment` bytes (the last one may be shorter) DEFLATE-d one by one:
    /// no match crosses a segment and each segment ends on a byte boundary,
    /// so a reader inflates any segment once it skips the earlier ones'
    /// compressed bytes (see [`SegmentedEntry`]). When that is not smaller,
    /// the entry is stored. A `segment` of 0 means the whole entry.
    pub fn add_segmented(&mut self, name: &str, data: &[u8], segment: usize) -> SegmentedEntry {
        let local_header_len = LOCAL_HEADER_LEN + name.len();
        if self.level > 0 && !data.is_empty() {
            let segment = if segment == 0 { data.len() } else { segment };
            let count = data.len().div_ceil(segment);
            let mut packed = Vec::with_capacity(data.len() / 2 + 16);
            let mut sizes = Vec::with_capacity(count);
            for (index, chunk) in data.chunks(segment).enumerate() {
                let before = packed.len();
                deflate::deflate_segment_into(chunk, self.level, index + 1 == count, &mut packed);
                sizes.push(packed.len() - before);
            }
            if packed.len() < data.len() {
                self.push(name, data, DEFLATED, &packed);
                return SegmentedEntry {
                    local_header_len,
                    compressed_segments: Some(sizes),
                };
            }
        }
        self.push(name, data, STORED, data);
        SegmentedEntry {
            local_header_len,
            compressed_segments: None,
        }
    }

    fn push(&mut self, name: &str, data: &[u8], method: u16, body: &[u8]) {
        let name = name.as_bytes().to_vec();
        let crc = crc32(&[data]);
        let size = u32_of(data.len());
        let compressed = u32_of(body.len());
        let offset = u32_of(self.out.len());
        // Local file header.
        self.out.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04]);
        self.out.extend_from_slice(&20u16.to_le_bytes());
        self.out.extend_from_slice(&UTF8_NAMES.to_le_bytes());
        self.out.extend_from_slice(&method.to_le_bytes());
        self.out.extend_from_slice(&0u16.to_le_bytes()); // time
        self.out.extend_from_slice(&DOS_DATE.to_le_bytes());
        self.out.extend_from_slice(&crc.to_le_bytes());
        self.out.extend_from_slice(&compressed.to_le_bytes());
        self.out.extend_from_slice(&size.to_le_bytes());
        self.out
            .extend_from_slice(&u16_of(name.len()).to_le_bytes());
        self.out.extend_from_slice(&0u16.to_le_bytes()); // extra
        self.out.extend_from_slice(&name);
        self.out.extend_from_slice(body);
        self.entries.push(Entry {
            name,
            crc,
            method,
            compressed,
            size,
            offset,
        });
    }

    /// Number of entries added so far.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// No entry yet.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Writes the central directory and returns the archive.
    pub fn finish(mut self) -> Vec<u8> {
        let start = u32_of(self.out.len());
        for e in &self.entries {
            self.out.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
            self.out.extend_from_slice(&20u16.to_le_bytes()); // made by
            self.out.extend_from_slice(&20u16.to_le_bytes()); // needed
            self.out.extend_from_slice(&UTF8_NAMES.to_le_bytes());
            self.out.extend_from_slice(&e.method.to_le_bytes());
            self.out.extend_from_slice(&0u16.to_le_bytes()); // time
            self.out.extend_from_slice(&DOS_DATE.to_le_bytes());
            self.out.extend_from_slice(&e.crc.to_le_bytes());
            self.out.extend_from_slice(&e.compressed.to_le_bytes());
            self.out.extend_from_slice(&e.size.to_le_bytes());
            self.out
                .extend_from_slice(&u16_of(e.name.len()).to_le_bytes());
            self.out.extend_from_slice(&0u16.to_le_bytes()); // extra
            self.out.extend_from_slice(&0u16.to_le_bytes()); // comment
            self.out.extend_from_slice(&0u16.to_le_bytes()); // disk
            self.out.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
            self.out.extend_from_slice(&0u32.to_le_bytes()); // external attrs
            self.out.extend_from_slice(&e.offset.to_le_bytes());
            self.out.extend_from_slice(&e.name);
        }
        let size = u32_of(self.out.len()).saturating_sub(start);
        let count = u16_of(self.entries.len());
        self.out.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
        self.out.extend_from_slice(&0u16.to_le_bytes());
        self.out.extend_from_slice(&0u16.to_le_bytes());
        self.out.extend_from_slice(&count.to_le_bytes());
        self.out.extend_from_slice(&count.to_le_bytes());
        self.out.extend_from_slice(&size.to_le_bytes());
        self.out.extend_from_slice(&start.to_le_bytes());
        self.out.extend_from_slice(&0u16.to_le_bytes());
        self.out
    }
}

/// An entry read back from an archive written by [`ZipWriter`] (tests and
/// round trips; not a general ZIP reader).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredEntry {
    /// Entry name.
    pub name: String,
    /// Entry bytes.
    pub data: Vec<u8>,
}

/// Bounds of [`stored_entries_with`]: an archive past either one is
/// refused before the entry that crosses it is inflated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZipLimits {
    /// Most entries.
    pub max_entries: usize,
    /// Most bytes of all entries together, once inflated.
    pub max_total: usize,
}

impl Default for ZipLimits {
    /// 65 535 entries (the classic ZIP count) and 1 GiB inflated.
    fn default() -> Self {
        Self {
            max_entries: 65_535,
            max_total: 1 << 30,
        }
    }
}

/// Lists the entries of `bytes` by walking the local headers, inflating the
/// DEFLATE ones, within [`ZipLimits::default`]. Returns `None` on a
/// malformed archive, another method, a CRC mismatch or an archive over the
/// limits.
pub fn stored_entries(bytes: &[u8]) -> Option<Vec<StoredEntry>> {
    stored_entries_with(bytes, ZipLimits::default())
}

/// [`stored_entries`] with explicit limits.
pub fn stored_entries_with(bytes: &[u8], limits: ZipLimits) -> Option<Vec<StoredEntry>> {
    let mut at = 0usize;
    let mut out = Vec::new();
    let mut total = 0usize;
    let u16_at = |i: usize| -> Option<u16> {
        Some(u16::from_le_bytes([*bytes.get(i)?, *bytes.get(i + 1)?]))
    };
    let u32_at = |i: usize| -> Option<u32> {
        Some(u32::from_le_bytes([
            *bytes.get(i)?,
            *bytes.get(i + 1)?,
            *bytes.get(i + 2)?,
            *bytes.get(i + 3)?,
        ]))
    };
    while bytes.get(at..at + 4)? == [0x50, 0x4b, 0x03, 0x04] {
        let method = u16_at(at + 8)?;
        let crc = u32_at(at + 14)?;
        let compressed = usize::try_from(u32_at(at + 18)?).ok()?;
        let size = usize::try_from(u32_at(at + 22)?).ok()?;
        if out.len() >= limits.max_entries {
            return None;
        }
        total = total.checked_add(size).filter(|&t| t <= limits.max_total)?;
        let name_len = usize::from(u16_at(at + 26)?);
        let extra_len = usize::from(u16_at(at + 28)?);
        let name_start = at + 30;
        let data_start = name_start + name_len + extra_len;
        let name =
            String::from_utf8(bytes.get(name_start..name_start + name_len)?.to_vec()).ok()?;
        let body = bytes.get(data_start..data_start + compressed)?;
        let data = match method {
            STORED if compressed == size => body.to_vec(),
            // The declared size is untrusted: more than the body can
            // inflate to is a lie, and the reservation follows the body.
            DEFLATED if size <= inflate::max_inflated(compressed) => {
                let mut data = Vec::with_capacity(inflate::initial_capacity(compressed, size));
                inflate::inflate(body, &mut data, size).ok()?;
                data
            }
            _ => return None,
        };
        if data.len() != size || crc32(&[&data]) != crc {
            return None;
        }
        out.push(StoredEntry { name, data });
        at = data_start + compressed;
    }
    Some(out)
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn crc32_matches_the_known_vector() {
        assert_eq!(crc32(&[b"123456789"]), 0xcbf4_3926);
        assert_eq!(crc32(&[b"1234", b"56789"]), 0xcbf4_3926);
        assert_eq!(crc32(&[]), 0);
    }

    #[test]
    fn stored_entries_round_trip_with_a_valid_directory() {
        let mut zip = ZipWriter::new();
        zip.add("a/b.txt", b"hello");
        zip.add("c.xml", b"<x/>");
        assert_eq!(zip.len(), 2);
        let bytes = zip.finish();
        let entries = stored_entries(&bytes).expect("stored");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name, "a/b.txt");
        assert_eq!(entries[0].data, b"hello");
        assert_eq!(entries[1].name, "c.xml");
        // End of central directory: 2 entries, directory right after the data.
        let end = bytes.len() - 22;
        assert_eq!(&bytes[end..end + 4], &[0x50, 0x4b, 0x05, 0x06]);
        assert_eq!(u16::from_le_bytes([bytes[end + 10], bytes[end + 11]]), 2);
        let dir_start = u32::from_le_bytes([
            bytes[end + 16],
            bytes[end + 17],
            bytes[end + 18],
            bytes[end + 19],
        ]) as usize;
        assert_eq!(&bytes[dir_start..dir_start + 4], &[0x50, 0x4b, 0x01, 0x02]);
    }

    #[test]
    fn a_corrupted_entry_is_rejected() {
        let mut zip = ZipWriter::new();
        zip.add("x", b"abc");
        let mut bytes = zip.finish();
        bytes[31] ^= 0xff; // first data byte after the 30-byte header and the 1-byte name
        assert!(stored_entries(&bytes).is_none());
    }

    /// Failed before (every entry was stored, method 0, whatever
    /// its content). A sheet's XML shrinks to under a fifth and reads back
    /// whole; a short entry, and `add_stored`, stay stored.
    #[test]
    fn a_repetitive_entry_is_deflated_and_reads_back() {
        let sheet: String = (0..2_000)
            .map(|r| format!("<row r=\"{r}\"><c t=\"n\"><v>{}</v></c></row>", r * 7))
            .collect();
        let mut zip = ZipWriter::new();
        zip.add("xl/worksheets/sheet1.xml", sheet.as_bytes());
        zip.add("tiny", b"ab");
        zip.add_stored("raw.xml", sheet.as_bytes());
        let bytes = zip.finish();
        let method = |at: usize| u16::from_le_bytes([bytes[at + 8], bytes[at + 9]]);
        assert_eq!(method(0), DEFLATED, "the sheet is deflated");
        let compressed = u32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]);
        assert!(
            (compressed as usize) * 5 < sheet.len(),
            "{compressed} of {} bytes",
            sheet.len()
        );
        let entries = stored_entries(&bytes).expect("valid archive");
        assert_eq!(entries[0].data, sheet.as_bytes());
        assert_eq!(entries[1].data, b"ab");
        assert_eq!(entries[2].data, sheet.as_bytes());
        // The stored ones keep method 0 (the second entry follows the first).
        let second = 30 + "xl/worksheets/sheet1.xml".len() + compressed as usize;
        assert_eq!(method(second), STORED, "a short entry is stored");
        assert!(
            bytes.len() < sheet.len() * 2,
            "only raw.xml is stored whole"
        );
    }

    /// A segmented entry reads back whole, its segment sizes add
    /// up to the compressed size, and every segment inflates on its own (it
    /// is closed here with an empty final stored block and a zlib frame).
    #[test]
    fn segmented_entries_inflate_segment_by_segment() {
        let text: Vec<u8> = (0..40_000u32)
            .flat_map(|i| format!("line {} of {}\n", i % 97, i % 13).into_bytes())
            .collect();
        for level in [0u8, 1, 6, 9] {
            let mut zip = ZipWriter::new().with_level(level);
            let info = zip.add_segmented("big.txt", &text, 65_536);
            assert_eq!(info.local_header_len, 30 + "big.txt".len());
            let bytes = zip.finish();
            let entries = stored_entries(&bytes).expect("valid archive");
            assert_eq!(entries[0].data, text, "level {level}");
            let Some(sizes) = info.compressed_segments else {
                assert_eq!(level, 0, "only level 0 stores this text");
                continue;
            };
            assert_eq!(sizes.len(), text.len().div_ceil(65_536));
            let compressed = u32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]);
            assert_eq!(sizes.iter().sum::<usize>(), compressed as usize);
            let mut at = info.local_header_len;
            for (index, (size, chunk)) in sizes.iter().zip(text.chunks(65_536)).enumerate() {
                let mut z = vec![0x78, 0x01];
                z.extend_from_slice(&bytes[at..at + size]);
                if index + 1 < sizes.len() {
                    z.extend_from_slice(&[0x01, 0x00, 0x00, 0xff, 0xff]);
                }
                z.extend_from_slice(&deflate::adler32(chunk).to_be_bytes());
                assert_eq!(zlib_decompress(&z, chunk.len()).expect("segment"), chunk);
                at += size;
            }
        }
    }
}
