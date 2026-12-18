//! In-house binary codec. Little-endian fixed-width integers, `u32` length
//! prefixes for strings and sequences. Decoding never trusts lengths: every
//! read is bounds-checked against the remaining input.

#[derive(Debug, Clone, PartialEq, Eq)]
/// Why decoding failed.
#[non_exhaustive]
pub enum WireCodecError {
    /// Input ended before a value was complete.
    Truncated,
    /// A string was not valid UTF-8.
    InvalidUtf8,
    /// An enum tag or bool byte had an unknown value.
    InvalidTag(u8),
    /// Bytes left over after the value.
    TrailingBytes(usize),
}

impl std::fmt::Display for WireCodecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Truncated => write!(f, "input truncated"),
            Self::InvalidUtf8 => write!(f, "invalid UTF-8"),
            Self::InvalidTag(t) => write!(f, "invalid tag {t}"),
            Self::TrailingBytes(n) => write!(f, "{n} trailing bytes"),
        }
    }
}
impl std::error::Error for WireCodecError {}

/// Reader over untrusted bytes.
#[derive(Debug)]
pub struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    /// Reads from the start of `bytes`.
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }
    /// Takes the next `n` bytes, or fails with `Truncated`.
    pub fn take(&mut self, n: usize) -> Result<&'a [u8], WireCodecError> {
        if self.bytes.len() < n {
            return Err(WireCodecError::Truncated);
        }
        let (head, tail) = self.bytes.split_at(n);
        self.bytes = tail;
        Ok(head)
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N], WireCodecError> {
        let mut out = [0u8; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }
    /// Number of bytes not read yet.
    pub fn remaining(&self) -> usize {
        self.bytes.len()
    }
    /// Fails if anything is left; call after decoding a whole message.
    pub fn finish(self) -> Result<(), WireCodecError> {
        match self.bytes.len() {
            0 => Ok(()),
            n => Err(WireCodecError::TrailingBytes(n)),
        }
    }
}

/// A value with a stable binary form.
pub trait Wire: Sized {
    /// Appends the binary form of the value to `out`.
    fn encode(&self, out: &mut Vec<u8>);
    /// Reads one value from `input`.
    fn decode(input: &mut Reader<'_>) -> Result<Self, WireCodecError>;

    /// Encodes the value into a new buffer.
    fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.encode(&mut out);
        out
    }
    /// Decodes a whole buffer; trailing bytes are an error.
    fn from_bytes(bytes: &[u8]) -> Result<Self, WireCodecError> {
        let mut reader = Reader::new(bytes);
        let value = Self::decode(&mut reader)?;
        reader.finish()?;
        Ok(value)
    }
}

macro_rules! wire_int {
    ($($t:ty),*) => {$(
        impl Wire for $t {
            fn encode(&self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.to_le_bytes());
            }
            fn decode(input: &mut Reader<'_>) -> Result<Self, WireCodecError> {
                Ok(<$t>::from_le_bytes(input.array()?))
            }
        }
    )*};
}
wire_int!(u8, u16, u32, u64, i32, i64, f32, f64);

impl Wire for bool {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(u8::from(*self));
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, WireCodecError> {
        match u8::decode(input)? {
            0 => Ok(false),
            1 => Ok(true),
            t => Err(WireCodecError::InvalidTag(t)),
        }
    }
}

fn encode_len(len: usize, out: &mut Vec<u8>) {
    // Lengths above u32::MAX cannot be framed anyway (frame limit is far lower).
    (len.min(u32::MAX as usize) as u32).encode(out);
}

/// Encodes a borrowed string exactly as [`String`]'s [`Wire::encode`] does
/// (`u32` length prefix, then the UTF-8 bytes), without owning it.
pub fn encode_str(value: &str, out: &mut Vec<u8>) {
    encode_len(value.len(), out);
    out.extend_from_slice(value.as_bytes());
}

impl Wire for String {
    fn encode(&self, out: &mut Vec<u8>) {
        encode_str(self, out);
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, WireCodecError> {
        let len = u32::decode(input)? as usize;
        let bytes = input.take(len)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| WireCodecError::InvalidUtf8)
    }
}

/// Most elements reserved up front while decoding a sequence; the rest grows
/// as elements decode. Independent of `size_of::<T>()`, so a frame of N bytes
/// never makes the decoder reserve N times the element size.
const MAX_PREALLOCATED_ELEMENTS: usize = 1024;

fn decode_capacity(declared: usize, remaining: usize) -> usize {
    declared.min(remaining).min(MAX_PREALLOCATED_ELEMENTS)
}

impl<T: Wire> Wire for Vec<T> {
    fn encode(&self, out: &mut Vec<u8>) {
        encode_len(self.len(), out);
        for item in self {
            item.encode(out);
        }
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, WireCodecError> {
        let len = u32::decode(input)? as usize;
        // Each element needs at least one byte of input, so a declared count
        // above the remaining bytes is a lie: reject it before looping (this
        // also stops a zero-sized `T` with a huge count from spinning the CPU).
        if len > input.remaining() {
            return Err(WireCodecError::Truncated);
        }
        // Never preallocate from an untrusted length: the vector grows as
        // elements really decode.
        let mut items = Vec::with_capacity(decode_capacity(len, input.remaining()));
        for _ in 0..len {
            items.push(T::decode(input)?);
        }
        Ok(items)
    }
}

impl<T: Wire> Wire for Option<T> {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            None => out.push(0),
            Some(value) => {
                out.push(1);
                value.encode(out);
            }
        }
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, WireCodecError> {
        match u8::decode(input)? {
            0 => Ok(None),
            1 => Ok(Some(T::decode(input)?)),
            t => Err(WireCodecError::InvalidTag(t)),
        }
    }
}

impl Wire for () {
    fn encode(&self, _: &mut Vec<u8>) {}
    fn decode(_: &mut Reader<'_>) -> Result<Self, WireCodecError> {
        Ok(())
    }
}

impl<A: Wire, B: Wire> Wire for (A, B) {
    fn encode(&self, out: &mut Vec<u8>) {
        self.0.encode(out);
        self.1.encode(out);
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, WireCodecError> {
        Ok((A::decode(input)?, B::decode(input)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_round_trip_and_bad_input_is_rejected() {
        let value = (
            String::from("olá 👋"),
            vec![Some(1u64), None, Some(u64::MAX)],
        );
        assert_eq!(
            <(String, Vec<Option<u64>>)>::from_bytes(&value.to_bytes()),
            Ok(value)
        );
        assert_eq!(f64::from_bytes(&1.5f64.to_bytes()), Ok(1.5));
        assert_eq!(
            String::from_bytes(&[5, 0, 0, 0, b'a']),
            Err(WireCodecError::Truncated)
        );
        assert_eq!(
            String::from_bytes(&[1, 0, 0, 0, 0xFF]),
            Err(WireCodecError::InvalidUtf8)
        );
        assert_eq!(bool::from_bytes(&[2]), Err(WireCodecError::InvalidTag(2)));
        assert_eq!(
            u8::from_bytes(&[1, 2]),
            Err(WireCodecError::TrailingBytes(1))
        );
        // A huge declared length does not allocate it.
        assert_eq!(
            Vec::<u8>::from_bytes(&[0xFF, 0xFF, 0xFF, 0xFF]),
            Err(WireCodecError::Truncated)
        );
    }

    #[test]
    fn huge_count_of_zero_sized_elements_is_rejected_without_looping() {
        let started = crate::conductor::clock_now();
        // 4-byte frame declaring u32::MAX elements of `()`.
        assert_eq!(
            Vec::<()>::from_bytes(&[0xFF, 0xFF, 0xFF, 0xFF]),
            Err(WireCodecError::Truncated)
        );
        assert!(crate::conductor::clock_now() - started < std::time::Duration::from_secs(1));
        // A count that fits the remaining bytes still decodes.
        assert_eq!(
            Vec::<()>::from_bytes(&[2, 0, 0, 0, 0xAA, 0xBB]),
            Err(WireCodecError::TrailingBytes(2))
        );
        assert_eq!(Vec::<u8>::from_bytes(&[2, 0, 0, 0, 7, 8]), Ok(vec![7u8, 8]));
    }

    #[test]
    fn preallocation_is_bounded_by_a_constant_not_by_the_frame() {
        // A 1 MiB frame of 8-byte elements must not reserve 1M * 8 bytes.
        let remaining = 1024 * 1024;
        let capacity = decode_capacity(remaining, remaining);
        assert_eq!(capacity, MAX_PREALLOCATED_ELEMENTS);
        assert!(capacity * std::mem::size_of::<u64>() <= remaining / 64);
        assert_eq!(decode_capacity(3, remaining), 3);
        assert_eq!(decode_capacity(u32::MAX as usize, 5), 5);
        // And a real frame still decodes in full.
        let values: Vec<u64> = (0..5000).collect();
        assert_eq!(Vec::<u64>::from_bytes(&values.to_bytes()), Ok(values));
    }
}

#[cfg(test)]
mod fuzz {
    use super::*;
    use crate::conductor::distributed::Envelope;

    /// A property-style sweep without a dependency: SplitMix64 bytes
    /// of every length up to a frame header's worth, decoded as envelopes
    /// and as the primitive types; nothing may panic, and a successful
    /// decode must re-encode to the same bytes.
    #[test]
    fn random_bytes_never_panic_and_round_trip_when_accepted() {
        let mut seed = 0x1234_5678_9abc_def0u64;
        for round in 0..4000u32 {
            seed = crate::conductor::timer::splitmix64(seed ^ u64::from(round));
            let len = (seed % 80) as usize;
            let mut bytes = Vec::with_capacity(len);
            let mut x = seed;
            while bytes.len() < len {
                x = crate::conductor::timer::splitmix64(x);
                bytes.extend_from_slice(&x.to_le_bytes());
            }
            bytes.truncate(len);
            if let Ok(envelope) = Envelope::from_bytes(&bytes) {
                assert_eq!(envelope.to_bytes(), bytes, "round {round}");
            }
            let _ = u32::from_bytes(&bytes);
            let _ = String::from_bytes(&bytes);
            let _ = <(u32, u32)>::from_bytes(&bytes);
            let _ = Vec::<u8>::from_bytes(&bytes);
        }
    }
}
