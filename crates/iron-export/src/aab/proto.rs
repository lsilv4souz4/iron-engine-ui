//! A minimal protocol buffers writer (wire format only, no schema): what
//! the App Bundle's `.pb` files and aapt2's protobuf XML need.
//!
//! Fields are written in the order they are called. Proto3 leaves out a
//! scalar equal to its default, but a field inside a `oneof` must be
//! written even then (`boolean_value = false` is a value), so the writer
//! never skips: the caller decides what to leave out.

/// Wire type of varint fields.
const VARINT: u8 = 0;
/// Wire type of length-delimited fields (strings, bytes, messages).
const LEN: u8 = 2;

/// One message being written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Message {
    bytes: Vec<u8>,
}

fn varint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

impl Message {
    /// An empty message.
    pub fn new() -> Self {
        Self::default()
    }

    fn tag(&mut self, field: u32, wire: u8) {
        varint(&mut self.bytes, u64::from(field) << 3 | u64::from(wire));
    }

    /// A `uint32`/`uint64`/enum field.
    pub fn uint(mut self, field: u32, value: u64) -> Self {
        self.tag(field, VARINT);
        varint(&mut self.bytes, value);
        self
    }

    /// An `int32` field: a negative value takes ten bytes (sign-extended to
    /// 64 bits), as the wire format says.
    pub fn int32(self, field: u32, value: i32) -> Self {
        self.uint(field, i64::from(value) as u64)
    }

    /// A `bool` field.
    pub fn bool(self, field: u32, value: bool) -> Self {
        self.uint(field, u64::from(value))
    }

    /// A `bytes` field.
    pub fn bytes(mut self, field: u32, value: &[u8]) -> Self {
        self.tag(field, LEN);
        varint(&mut self.bytes, value.len() as u64);
        self.bytes.extend_from_slice(value);
        self
    }

    /// A `string` field.
    pub fn string(self, field: u32, value: &str) -> Self {
        self.bytes(field, value.as_bytes())
    }

    /// A `string` field, left out when empty (the proto3 default).
    pub fn string_opt(self, field: u32, value: &str) -> Self {
        if value.is_empty() {
            self
        } else {
            self.string(field, value)
        }
    }

    /// An embedded message field (written even when empty: presence).
    pub fn message(self, field: u32, value: &Message) -> Self {
        self.bytes(field, &value.bytes)
    }

    /// The encoded bytes.
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    /// The encoded bytes so far.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::Message;

    #[test]
    fn the_wire_format_matches_the_protobuf_examples() {
        // From the protobuf encoding guide: field 1 = 150 is 08 96 01, and
        // field 2 = "testing" is 12 07 74 65 73 74 69 6e 67.
        assert_eq!(Message::new().uint(1, 150).into_bytes(), [0x08, 0x96, 0x01]);
        assert_eq!(
            Message::new().string(2, "testing").into_bytes(),
            [0x12, 0x07, b't', b'e', b's', b't', b'i', b'n', b'g']
        );
        // Field 3 holding the message {1: 150}: 1a 03 08 96 01.
        let inner = Message::new().uint(1, 150);
        assert_eq!(
            Message::new().message(3, &inner).into_bytes(),
            [0x1a, 0x03, 0x08, 0x96, 0x01]
        );
        // int32 -1 is ten bytes; false is still written; field 16 needs a
        // two-byte tag.
        assert_eq!(
            Message::new().int32(1, -1).into_bytes(),
            [0x08, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01]
        );
        assert_eq!(Message::new().bool(8, false).into_bytes(), [0x40, 0x00]);
        assert_eq!(Message::new().uint(16, 1).into_bytes(), [0x80, 0x01, 0x01]);
        assert_eq!(Message::new().string_opt(1, "").into_bytes(), [] as [u8; 0]);
    }
}
