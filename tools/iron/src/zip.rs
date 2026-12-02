//! Minimal ZIP writer (method "stored", no compression) so the CLI needs no
//! archive crate. Produces archives Windows Explorer, `Expand-Archive` and
//! every unzip tool read.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

/// CRC-32 (IEEE) of `data`.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

struct Entry {
    name: String,
    crc: u32,
    size: u32,
    offset: u32,
}

fn too_big() -> io::Error {
    io::Error::other("file too large for ZIP without ZIP64 (4 GiB)")
}

/// Writes `files` (archive name, contents) into `out`.
pub fn write_zip(out: &Path, files: &[(String, Vec<u8>)]) -> io::Result<()> {
    let mut buf: Vec<u8> = Vec::new();
    let mut entries = Vec::with_capacity(files.len());
    // 1980-01-01 00:00 (DOS date/time): reproducible archives.
    let (time, date) = (0_u16, (1_u16 << 5) | 1);
    for (name, data) in files {
        let offset = u32::try_from(buf.len()).map_err(|_| too_big())?;
        let size = u32::try_from(data.len()).map_err(|_| too_big())?;
        let crc = crc32(data);
        let name_len = u16::try_from(name.len()).map_err(|_| too_big())?;
        buf.write_all(&0x0403_4b50_u32.to_le_bytes())?;
        buf.write_all(&20_u16.to_le_bytes())?; // version needed
        buf.write_all(&0x0800_u16.to_le_bytes())?; // UTF-8 names
        buf.write_all(&0_u16.to_le_bytes())?; // stored
        buf.write_all(&time.to_le_bytes())?;
        buf.write_all(&date.to_le_bytes())?;
        buf.write_all(&crc.to_le_bytes())?;
        buf.write_all(&size.to_le_bytes())?;
        buf.write_all(&size.to_le_bytes())?;
        buf.write_all(&name_len.to_le_bytes())?;
        buf.write_all(&0_u16.to_le_bytes())?;
        buf.write_all(name.as_bytes())?;
        buf.write_all(data)?;
        entries.push(Entry {
            name: name.clone(),
            crc,
            size,
            offset,
        });
    }
    let central = u32::try_from(buf.len()).map_err(|_| too_big())?;
    for e in &entries {
        let name_len = u16::try_from(e.name.len()).map_err(|_| too_big())?;
        buf.write_all(&0x0201_4b50_u32.to_le_bytes())?;
        buf.write_all(&20_u16.to_le_bytes())?; // made by
        buf.write_all(&20_u16.to_le_bytes())?; // needed
        buf.write_all(&0x0800_u16.to_le_bytes())?;
        buf.write_all(&0_u16.to_le_bytes())?;
        buf.write_all(&time.to_le_bytes())?;
        buf.write_all(&date.to_le_bytes())?;
        buf.write_all(&e.crc.to_le_bytes())?;
        buf.write_all(&e.size.to_le_bytes())?;
        buf.write_all(&e.size.to_le_bytes())?;
        buf.write_all(&name_len.to_le_bytes())?;
        buf.write_all(&[0; 8])?; // extra, comment, disk, internal attrs
        buf.write_all(&0_u32.to_le_bytes())?; // external attrs
        buf.write_all(&e.offset.to_le_bytes())?;
        buf.write_all(e.name.as_bytes())?;
    }
    let central_size = u32::try_from(buf.len()).map_err(|_| too_big())? - central;
    let count = u16::try_from(entries.len()).map_err(|_| too_big())?;
    buf.write_all(&0x0605_4b50_u32.to_le_bytes())?;
    buf.write_all(&[0; 4])?;
    buf.write_all(&count.to_le_bytes())?;
    buf.write_all(&count.to_le_bytes())?;
    buf.write_all(&central_size.to_le_bytes())?;
    buf.write_all(&central.to_le_bytes())?;
    buf.write_all(&0_u16.to_le_bytes())?;
    fs::write(out, buf)
}

/// Every file under `root` as (forward-slash relative name, contents),
/// sorted, each name prefixed with `prefix/`.
pub fn collect_dir(root: &Path, prefix: &str) -> io::Result<Vec<(String, Vec<u8>)>> {
    fn walk(dir: &Path, rel: &str, out: &mut Vec<(String, Vec<u8>)>) -> io::Result<()> {
        let mut items: Vec<_> = fs::read_dir(dir)?.collect::<Result<_, _>>()?;
        items.sort_by_key(std::fs::DirEntry::file_name);
        for item in items {
            let name = item.file_name().to_string_lossy().into_owned();
            let rel = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            if item.file_type()?.is_dir() {
                walk(&item.path(), &rel, out)?;
            } else {
                out.push((rel, fs::read(item.path())?));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(root, prefix, &mut out)?;
    Ok(out)
}

/// Names of the entries in the central directory of a ZIP written above.
#[cfg(test)]
pub fn list_names(data: &[u8]) -> Vec<String> {
    let mut names = Vec::new();
    let mut i = 0;
    while let Some(sig) = data.get(i..i + 4) {
        if sig != 0x0201_4b50_u32.to_le_bytes() {
            i += 1;
            continue;
        }
        let len = |at: usize| {
            data.get(at..at + 2)
                .map_or(0, |b| usize::from(u16::from_le_bytes([b[0], b[1]])))
        };
        let (name_len, extra, comment) = (len(i + 28), len(i + 30), len(i + 32));
        if let Some(name) = data.get(i + 46..i + 46 + name_len) {
            names.push(String::from_utf8_lossy(name).into_owned());
        }
        i += 46 + name_len + extra + comment;
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_of_known_string() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
}
