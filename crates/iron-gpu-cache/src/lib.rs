//! Wgpu pipeline cache kept on disk between runs.
//!
//! **Depends on:** no other workspace crate.
//!
//! [`create_for`] turns bytes saved by [`encode_for`] into a
//! [`wgpu::PipelineCache`] for the device; [`encode_for`] wraps the cache
//! data for storage. Both read the adapter from the device itself. Only
//! Vulkan has [`wgpu::Features::PIPELINE_CACHE`]; elsewhere [`create_for`]
//! gives `None` and the host keeps compiling as before.
//!
//! `wgpu::Device::create_pipeline_cache` is `unsafe` because the driver
//! reads the bytes. A header guards them: format version, the wgpu version,
//! the adapter key (vendor, device, driver) and a checksum. Anything
//! that does not match is dropped and the cache starts empty.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` of the crate
// runs as a `#[wasm_bindgen_test]`. Test builds only.
#[cfg(all(test, target_arch = "wasm32"))]
#[macro_use]
extern crate iron_wasm_test;

use wgpu::{AdapterInfo, Device, Features, PipelineCache, PipelineCacheDescriptor};

const MAGIC: &[u8; 4] = b"IRPC";
const FORMAT: u32 = 2;
/// wgpu major version the data belongs to.
const WGPU: u32 = 30;

/// The feature the device must be created with, when the adapter has it.
pub fn feature(adapter_features: Features) -> Features {
    adapter_features & Features::PIPELINE_CACHE
}

/// Storage key for this adapter (`None` where wgpu keeps no cache).
pub fn key(info: &AdapterInfo) -> Option<String> {
    wgpu::util::pipeline_cache_key(info)
}

/// What the header must match: the storage key plus the driver and its
/// version (a driver update invalidates the data; wgpu checks this too, but
/// the bytes never reach the driver this way) and the size of a pointer,
/// which wgpu's own header carries: data of a 32-bit build is refused here
/// by a 64-bit one, instead of being called valid and then dropped.
fn fingerprint(info: &AdapterInfo) -> Option<String> {
    Some(format!(
        "{}|{}|{}|{}",
        key(info)?,
        info.driver,
        info.driver_info,
        usize::BITS
    ))
}

/// Eight bytes a step: a cache is read and written while the app starts, and
/// a byte at a time took eight times longer. Each step can be undone, so a
/// change inside one word always changes the sum.
fn sum(bytes: &[u8]) -> u64 {
    const FACTOR: u64 = 0x9E37_79B9_7F4A_7C15;
    let step = |sum: u64, word: u64| (sum.rotate_left(23) ^ word).wrapping_mul(FACTOR);
    let (words, rest) = bytes.as_chunks::<8>();
    let sum = words
        .iter()
        .fold(bytes.len() as u64, |s, w| step(s, u64::from_le_bytes(*w)));
    let mut last = [0; 8];
    for (to, from) in last.iter_mut().zip(rest) {
        *to = *from;
    }
    let sum = step(sum, u64::from_le_bytes(last));
    sum ^ (sum >> 32)
}

/// `data` (from [`PipelineCache::get_data`]) of `device` with the header,
/// ready to store. `None` when the adapter has no key (every backend but
/// Vulkan): such a blob could never be read back.
pub fn encode_for(device: &Device, data: &[u8]) -> Option<Vec<u8>> {
    encode_with(&device.adapter_info(), data)
}

fn encode_with(info: &AdapterInfo, data: &[u8]) -> Option<Vec<u8>> {
    let key = fingerprint(info)?;
    let mut out = Vec::with_capacity(data.len() + 64 + key.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&FORMAT.to_le_bytes());
    out.extend_from_slice(&WGPU.to_le_bytes());
    out.extend_from_slice(&(key.len() as u32).to_le_bytes());
    out.extend_from_slice(key.as_bytes());
    out.extend_from_slice(&(data.len() as u64).to_le_bytes());
    out.extend_from_slice(&sum(data).to_le_bytes());
    out.extend_from_slice(data);
    Some(out)
}

fn take<'a>(bytes: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (head, rest) = bytes.split_at_checked(n)?;
    *bytes = rest;
    Some(head)
}

fn u32_of(bytes: &mut &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(take(bytes, 4)?.try_into().ok()?))
}

fn u64_of(bytes: &mut &[u8]) -> Option<u64> {
    Some(u64::from_le_bytes(take(bytes, 8)?.try_into().ok()?))
}

/// The cache data inside `stored` when the header matches this adapter and
/// the checksum holds; `None` otherwise.
pub fn decode<'a>(info: &AdapterInfo, stored: &'a [u8]) -> Option<&'a [u8]> {
    let mut bytes = stored;
    if take(&mut bytes, 4)? != MAGIC || u32_of(&mut bytes)? != FORMAT || u32_of(&mut bytes)? != WGPU
    {
        return None;
    }
    let key_len = usize::try_from(u32_of(&mut bytes)?).ok()?;
    if take(&mut bytes, key_len)? != fingerprint(info)?.as_bytes() {
        return None;
    }
    let len = usize::try_from(u64_of(&mut bytes)?).ok()?;
    let stored_sum = u64_of(&mut bytes)?;
    (bytes.len() == len && sum(bytes) == stored_sum).then_some(bytes)
}

/// What the stored bytes are for an adapter: the answer a host reports, so a
/// slow start can be told from a cache that was not there or was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Stored {
    /// Nothing was stored: the first run, or the storage was cleared.
    Missing,
    /// The bytes do not belong to this adapter and driver, or are damaged:
    /// the cache starts empty.
    Refused,
    /// The header matches: this many bytes of cache data seed the cache.
    Valid(usize),
}

/// What `stored` is for the adapter `info` (see [`decode`]).
pub fn stored_state(info: &AdapterInfo, stored: Option<&[u8]>) -> Stored {
    match stored {
        None => Stored::Missing,
        Some(bytes) => {
            decode(info, bytes).map_or(Stored::Refused, |data| Stored::Valid(data.len()))
        }
    }
}

/// A checksum of stored bytes, to tell that what would be written
/// is what is already there.
pub fn checksum(bytes: &[u8]) -> u64 {
    sum(bytes)
}

/// A pipeline cache for `device`, seeded with `stored` when it is valid for
/// the device's own adapter. `None` when the device was created without
/// [`wgpu::Features::PIPELINE_CACHE`] (every backend but Vulkan).
pub fn create_for(device: &Device, stored: Option<&[u8]>) -> Option<PipelineCache> {
    seeded(device, &device.adapter_info(), stored)
}

/// `info` must be the adapter of `device` (`create_for` reads it from the
/// device).
fn seeded(device: &Device, info: &AdapterInfo, stored: Option<&[u8]>) -> Option<PipelineCache> {
    if !device.features().contains(Features::PIPELINE_CACHE) {
        return None;
    }
    let data = stored.and_then(|s| decode(info, s));
    #[allow(unsafe_code)]
    // SAFETY: the driver reads `data`, so it must not be arbitrary bytes.
    // `data` is `None` or passed `decode` for the device's own adapter
    // (`info` is the device's, per `create_for`):
    // - magic and format version of this crate's header;
    // - the wgpu major version (`WGPU`, checked against Cargo.toml by a test);
    // - the adapter key: backend, vendor, device, driver and driver version;
    // - the stored length equals the bytes left, and their checksum
    //   matches. It detects accidental corruption (a torn or truncated
    //   write), not tampering: anything that can write to the user's storage
    //   can forge a blob that passes. The threat model is storage the user
    //   owns.
    // wgpu-core then validates its own header inside the data (magic,
    // header version and ABI, backend and adapter key, validation key, data
    // size; `validate_pipeline_cache` in wgpu-core) before any byte
    // reaches the driver, and `fallback` makes it start an empty cache when
    // that check or the driver rejects the data.
    let cache = unsafe {
        device.create_pipeline_cache(&PipelineCacheDescriptor {
            label: Some("iron pipeline cache"),
            data,
            fallback: true,
        })
    };
    Some(cache)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> AdapterInfo {
        let mut info = AdapterInfo::new(wgpu::DeviceType::DiscreteGpu, wgpu::Backend::Vulkan);
        info.name = "GPU".into();
        info.vendor = 0x10de;
        info.device = 0x2c04;
        info.driver = "nvidia".into();
        info.driver_info = "1.0".into();
        info
    }

    #[test]
    fn the_stored_state_tells_missing_from_refused_from_valid() {
        let info = info();
        let stored = encode_with(&info, b"pipelines").unwrap_or_default();
        assert_eq!(stored_state(&info, None), Stored::Missing);
        assert_eq!(stored_state(&info, Some(&stored)), Stored::Valid(9));
        let other = AdapterInfo {
            driver_info: "2.0".into(),
            ..info.clone()
        };
        assert_eq!(stored_state(&other, Some(&stored)), Stored::Refused);
        assert_eq!(stored_state(&info, Some(b"junk")), Stored::Refused);
        assert_eq!(checksum(&stored), checksum(&stored.clone()));
        assert_ne!(checksum(&stored), checksum(b"junk"));
    }

    #[test]
    fn round_trips_and_rejects_any_change() {
        let info = info();
        assert!(key(&info).is_some(), "Vulkan has a key");
        let stored = encode_with(&info, b"pipelines").unwrap_or_default();
        assert_eq!(decode(&info, &stored), Some(&b"pipelines"[..]));
        // One flipped data byte: checksum fails.
        let mut bad = stored.clone();
        if let Some(last) = bad.last_mut() {
            *last ^= 1;
        }
        assert_eq!(decode(&info, &bad), None);
        // Another driver: another key.
        let other = AdapterInfo {
            driver_info: "2.0".into(),
            ..info.clone()
        };
        assert_eq!(decode(&other, &stored), None);
        // Truncated or empty files.
        assert_eq!(decode(&info, &stored[..stored.len() - 1]), None);
        assert_eq!(decode(&info, &[]), None);
    }

    /// Any one bit, any two words swapped and any length: another sum.
    #[test]
    fn the_sum_tells_every_small_change() {
        let bytes: Vec<u8> = (0..67u8).collect();
        let whole = sum(&bytes);
        for at in 0..bytes.len() * 8 {
            let mut other = bytes.clone();
            if let Some(byte) = other.get_mut(at / 8) {
                *byte ^= 1 << (at % 8);
            }
            assert_ne!(sum(&other), whole, "bit {at}");
        }
        let mut swapped = bytes.clone();
        swapped.rotate_left(8);
        assert_ne!(sum(&swapped), whole);
        for n in 0..bytes.len() {
            assert_ne!(sum(&bytes[..n]), whole, "{n} bytes");
            assert_ne!(sum(&vec![0; n]), sum(&vec![0; n + 1]), "{n} zeros");
        }
    }

    /// Every field of the header is checked: a wrong magic, format,
    /// wgpu version, key length (including one past the file), data length
    /// or trailing bytes reject the file without reading past it.
    #[test]
    fn every_header_field_is_checked() {
        let info = info();
        let stored = encode_with(&info, b"pipelines").unwrap_or_default();
        let at = |offset: usize, value: u8| {
            let mut bad = stored.clone();
            if let Some(b) = bad.get_mut(offset) {
                *b = value;
            }
            bad
        };
        // Magic (bytes 0..4), format (4..8), wgpu version (8..12).
        assert_eq!(decode(&info, &at(0, b'X')), None, "magic");
        assert_eq!(decode(&info, &at(4, 0xEE)), None, "format");
        assert_eq!(decode(&info, &at(8, 0xEE)), None, "wgpu version");
        // Key length (12..16): u32::MAX points far past the file.
        let mut huge = stored.clone();
        if let Some(k) = huge.get_mut(12..16) {
            k.copy_from_slice(&u32::MAX.to_le_bytes());
        }
        assert_eq!(decode(&info, &huge), None, "key length past the file");
        // Data length (right after the key): one more than the data.
        let key_len = fingerprint(&info).map_or(0, |k| k.len());
        let len_at = 16 + key_len;
        let mut longer = stored.clone();
        if let Some(l) = longer.get_mut(len_at..len_at + 8) {
            l.copy_from_slice(&10u64.to_le_bytes());
        }
        assert_eq!(decode(&info, &longer), None, "data length");
        // A byte appended after the data.
        let mut trailing = stored.clone();
        trailing.push(0);
        assert_eq!(decode(&info, &trailing), None, "trailing bytes");
    }

    /// An adapter with no key (any backend but Vulkan) gets nothing to
    /// store, instead of a blob that `decode` can never accept.
    #[test]
    fn encode_without_a_key_writes_nothing() {
        let gl = AdapterInfo {
            backend: wgpu::Backend::Gl,
            ..info()
        };
        assert_eq!(key(&gl), None);
        assert_eq!(encode_with(&gl, b"pipelines"), None, "nothing to store");
    }

    /// `WGPU` is the major version of the `wgpu` dependency in this
    /// crate's Cargo.toml; a bump of one without the other fails here.
    #[test]
    fn wgpu_constant_matches_cargo_toml() {
        let manifest = include_str!("../Cargo.toml");
        let version = manifest
            .lines()
            .find_map(|line| line.trim().strip_prefix("wgpu = { version = \""))
            .and_then(|rest| rest.split('.').next())
            .and_then(|major| major.parse::<u32>().ok());
        assert_eq!(version, Some(WGPU), "WGPU must follow Cargo.toml");
    }
}
