//! `AppxBlockMap.xml` and `[Content_Types].xml`, the two footprint files
//! an MSIX package carries besides its manifest.
//!
//! The block map lists every file of the package except itself, the
//! content types and the signature, in ZIP order. For each file: its name
//! with `\` separators, its size, the size of its ZIP local file header
//! (`LfhSize`), and one `Block` per 64 KiB of uncompressed data with the
//! base64 SHA-256 of that block. When the file is DEFLATE-d, each block is
//! compressed on its own and its `Size` is the compressed size; a stored
//! file's blocks have no `Size`. The system checks every hash while it
//! reads the package, so one wrong byte refuses the whole package.

use crate::path;
use crate::xml::escape;
use iron_engine_runtime::common::{base64, sha256::sha256};
use std::fmt::Write as _;

/// Uncompressed bytes per block.
pub const BLOCK_SIZE: usize = 64 * 1024;

/// One file as the ZIP holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MappedFile {
    /// Package path with `/` separators.
    pub name: String,
    /// Uncompressed size.
    pub size: usize,
    /// ZIP local file header size (name included).
    pub lfh_size: usize,
    /// `(sha256, compressed size)` of each 64 KiB block.
    pub blocks: Vec<([u8; 32], Option<usize>)>,
}

impl MappedFile {
    /// The block list of `data`, with the compressed sizes the ZIP writer
    /// reported (`None` when the file is stored).
    pub fn new(name: &str, data: &[u8], lfh_size: usize, compressed: Option<&[usize]>) -> Self {
        let blocks = data
            .chunks(BLOCK_SIZE)
            .enumerate()
            .map(|(i, block)| (sha256(block), compressed.and_then(|c| c.get(i).copied())))
            .collect();
        Self {
            name: name.to_owned(),
            size: data.len(),
            lfh_size,
            blocks,
        }
    }
}

/// `AppxBlockMap.xml` of `files` (in ZIP order).
pub(crate) fn block_map(files: &[MappedFile]) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\"?>\n<BlockMap xmlns=\"http://schemas.microsoft.com/appx/2010/blockmap\" HashMethod=\"http://www.w3.org/2001/04/xmlenc#sha256\">\n",
    );
    for file in files {
        let _ = write!(
            out,
            "<File Name=\"{}\" Size=\"{}\" LfhSize=\"{}\">",
            escape(&file.name.replace('/', "\\")),
            file.size,
            file.lfh_size
        );
        for (hash, size) in &file.blocks {
            let _ = match size {
                Some(size) => write!(
                    out,
                    "<Block Hash=\"{}\" Size=\"{size}\"/>",
                    base64::encode(hash)
                ),
                None => write!(out, "<Block Hash=\"{}\"/>", base64::encode(hash)),
            };
        }
        out.push_str("</File>\n");
    }
    out.push_str("</BlockMap>\n");
    out
}

/// Content type of a file extension (lowercase).
fn content_type(extension: &str) -> &'static str {
    match extension {
        "exe" | "dll" => "application/x-msdownload",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "ico" => "image/vnd.microsoft.icon",
        "svg" => "image/svg+xml",
        "xml" => "application/xml",
        "json" => "application/json",
        "txt" | "md" => "text/plain",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" => "application/javascript",
        "wasm" => "application/wasm",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

/// `[Content_Types].xml` for the package `parts` (paths with `/`; the
/// manifest and the block map get their own overrides). One `Default` per
/// extension, case-insensitive as OPC says; a part without an extension
/// gets an `Override`.
pub(crate) fn content_types(parts: &[&str]) -> String {
    let mut defaults: Vec<String> = Vec::new();
    let mut overrides: Vec<&str> = Vec::new();
    for part in parts {
        if *part == "AppxManifest.xml" {
            continue;
        }
        match path::extension(part) {
            Some(ext) if !defaults.contains(&ext) => defaults.push(ext),
            Some(_) => {}
            None => overrides.push(part),
        }
    }
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">",
    );
    for ext in &defaults {
        let _ = write!(
            out,
            "<Default Extension=\"{}\" ContentType=\"{}\"/>",
            escape(ext),
            content_type(ext)
        );
    }
    for part in overrides {
        let _ = write!(
            out,
            "<Override PartName=\"/{}\" ContentType=\"application/octet-stream\"/>",
            escape(part)
        );
    }
    out.push_str("<Override PartName=\"/AppxManifest.xml\" ContentType=\"application/vnd.ms-appx.manifest+xml\"/>");
    out.push_str("<Override PartName=\"/AppxBlockMap.xml\" ContentType=\"application/vnd.ms-appx.blockmap+xml\"/>");
    out.push_str("</Types>\n");
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::xml::check_well_formed;

    /// Hand-computed case: 65 537 bytes of 'a' are two blocks, a full one
    /// and one byte. SHA-256 of 65 536 'a' and of "a" in base64, from
    /// `python -c "import hashlib,base64; ..."` (independent of our code).
    #[test]
    fn blocks_are_64_kib_with_base64_sha256() {
        let data = vec![b'a'; BLOCK_SIZE + 1];
        let file = MappedFile::new("Assets/a.bin", &data, 42, Some(&[100, 3]));
        assert_eq!(file.blocks.len(), 2);
        let xml = block_map(&[file]);
        assert!(check_well_formed(&xml).is_ok(), "{xml}");
        let full = "v3GLb2U768GE4UefGTW42pdNcBuJOvz0nnAfPi+fnFo=";
        let one = "ypeBEsobvcr6wjGzmiPcTaeG7/gUfE5yuYB3ha/uSLs=";
        assert!(
            xml.contains(&format!(
                "<File Name=\"Assets\\a.bin\" Size=\"65537\" LfhSize=\"42\"><Block Hash=\"{full}\" Size=\"100\"/><Block Hash=\"{one}\" Size=\"3\"/></File>"
            )),
            "{xml}"
        );
        // Stored: no Size on the blocks; an empty file has no block.
        let stored = block_map(&[
            MappedFile::new("x", b"a", 31, None),
            MappedFile::new("empty.txt", b"", 39, None),
        ]);
        assert!(stored.contains(&format!(
            "<File Name=\"x\" Size=\"1\" LfhSize=\"31\"><Block Hash=\"{one}\"/></File>"
        )));
        assert!(stored.contains("<File Name=\"empty.txt\" Size=\"0\" LfhSize=\"39\"></File>"));
    }

    #[test]
    fn content_types_have_one_default_per_extension() {
        let xml = content_types(&[
            "App.exe",
            "Assets/A.PNG",
            "Assets/b.png",
            "LICENSE",
            "AppxManifest.xml",
        ]);
        assert!(check_well_formed(&xml).is_ok(), "{xml}");
        assert_eq!(xml.matches("Extension=\"png\"").count(), 1);
        assert!(
            xml.contains("<Default Extension=\"exe\" ContentType=\"application/x-msdownload\"/>")
        );
        assert!(xml.contains(
            "<Override PartName=\"/LICENSE\" ContentType=\"application/octet-stream\"/>"
        ));
        assert!(
            !xml.contains("Extension=\"xml\""),
            "the manifest has its override"
        );
        assert!(xml.contains("PartName=\"/AppxBlockMap.xml\""));
    }
}
