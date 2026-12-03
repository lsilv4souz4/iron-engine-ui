//! E1 (global evaluation, S1/S2): a tiny archive or image whose header declares a
//! huge size must be refused without reserving that size. The reader used to
//! call `Vec::with_capacity(size)` with `size` taken from the ZIP header (up to
//! 4 GiB) and the zlib decoder reserved `min(limit, 256 MiB)` up front, so a
//! 100-byte file could take the process down.
//!
//! The largest single allocation of the measuring thread is recorded by a
//! global allocator that forwards every call to `System`.
#![allow(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

#[cfg(feature = "image-png")]
use iron_engine_core::archive::crc32;
use iron_engine_core::archive::stored_entries;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static LARGEST: Cell<usize> = const { Cell::new(0) };
}

fn note(size: usize) {
    if COUNTING.try_with(Cell::get).unwrap_or(false) {
        let _ = LARGEST.try_with(|c| c.set(c.get().max(size)));
    }
}

struct Largest;

// SAFETY: every method forwards its arguments unchanged to `System`, which
// upholds the `GlobalAlloc` contract; the thread locals are const-initialised
// `Cell`s, so recording never allocates.
unsafe impl GlobalAlloc for Largest {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        System.alloc(layout)
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        System.alloc_zeroed(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note(new_size);
        System.realloc(ptr, layout, new_size)
    }
}

#[global_allocator]
static GLOBAL: Largest = Largest;

/// Runs `f` and returns the largest single allocation it made on this thread.
fn largest_allocation(f: impl FnOnce()) -> usize {
    LARGEST.with(|c| c.set(0));
    COUNTING.with(|c| c.set(true));
    f();
    COUNTING.with(|c| c.set(false));
    LARGEST.with(Cell::get)
}

const ONE_MIB: usize = 1 << 20;

/// One ZIP local header for a DEFLATE entry whose body is an empty final
/// fixed-Huffman block (2 bytes) but whose header declares `size` bytes.
fn zip_declaring(size: u32) -> Vec<u8> {
    let body = [0x03u8, 0x00];
    let name = b"x";
    let mut z = vec![0x50, 0x4b, 0x03, 0x04];
    z.extend_from_slice(&20u16.to_le_bytes()); // version
    z.extend_from_slice(&0u16.to_le_bytes()); // flags
    z.extend_from_slice(&8u16.to_le_bytes()); // DEFLATED
    z.extend_from_slice(&0u16.to_le_bytes()); // time
    z.extend_from_slice(&0u16.to_le_bytes()); // date
    z.extend_from_slice(&0u32.to_le_bytes()); // crc
    z.extend_from_slice(&(body.len() as u32).to_le_bytes());
    z.extend_from_slice(&size.to_le_bytes());
    z.extend_from_slice(&(name.len() as u16).to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes()); // extra
    z.extend_from_slice(name);
    z.extend_from_slice(&body);
    z
}

#[test]
fn a_zip_declaring_4_gib_is_refused_without_reserving_it() {
    let zip = zip_declaring(u32::MAX);
    assert!(zip.len() < 100);
    let mut result = Some(Vec::new());
    let largest = largest_allocation(|| result = stored_entries(&zip));
    assert!(result.is_none(), "the entry inflates to 0 bytes, not 4 GiB");
    assert!(
        largest < ONE_MIB,
        "largest allocation was {largest} bytes for a {}-byte archive",
        zip.len()
    );
}

#[test]
fn a_valid_zip_still_round_trips() {
    let data: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    let mut w = iron_engine_core::archive::ZipWriter::new();
    w.add("big.bin", &data);
    w.add("small.txt", b"hello");
    let bytes = w.finish();
    let entries = stored_entries(&bytes).expect("valid archive");
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].data, data);
    assert_eq!(entries[1].data, b"hello");
}

#[cfg(feature = "image-png")]
fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(&[kind, data]).to_be_bytes());
}

#[cfg(feature = "image-png")]
#[test]
fn a_png_declaring_256_mib_with_an_empty_stream_is_refused_without_reserving_it() {
    use iron_engine_core::image::{decode_png, DecodeLimits};
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&16_384u32.to_be_bytes());
    ihdr.extend_from_slice(&4_096u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA, no interlace
    png_chunk(&mut png, b"IHDR", &ihdr);
    // zlib header, empty final fixed block, Adler-32 of nothing (1).
    png_chunk(&mut png, b"IDAT", &[0x78, 0x9c, 0x03, 0x00, 0, 0, 0, 1]);
    png_chunk(&mut png, b"IEND", &[]);
    assert!(png.len() < 100);
    let mut ok = true;
    let largest = largest_allocation(|| ok = decode_png(&png, &DecodeLimits::default()).is_ok());
    assert!(!ok, "the stream is empty");
    assert!(
        largest < ONE_MIB,
        "largest allocation was {largest} bytes for a {}-byte PNG",
        png.len()
    );
}

#[test]
fn zip_limits_bound_the_entry_count_and_the_inflated_total() {
    use iron_engine_core::archive::{stored_entries_with, ZipLimits, ZipWriter};
    let mut w = ZipWriter::new();
    for i in 0..5 {
        w.add(&format!("{i}"), &[b'a'; 1000]);
    }
    let bytes = w.finish();
    let all = ZipLimits {
        max_entries: 5,
        max_total: 5000,
    };
    assert_eq!(stored_entries_with(&bytes, all).map(|e| e.len()), Some(5));
    let fewer = ZipLimits {
        max_entries: 4,
        ..all
    };
    assert!(stored_entries_with(&bytes, fewer).is_none());
    let smaller = ZipLimits {
        max_total: 4999,
        ..all
    };
    // Refused before the fifth entry is inflated.
    let largest = largest_allocation(|| assert!(stored_entries_with(&bytes, smaller).is_none()));
    assert!(largest < ONE_MIB);
    assert_eq!(ZipLimits::default().max_entries, 65_535);
}
