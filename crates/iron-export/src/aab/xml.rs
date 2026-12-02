//! aapt2's protobuf XML (`aapt.pb.XmlNode` of `Resources.proto`): the form
//! of `AndroidManifest.xml` inside an App Bundle.
//!
//! The messages and field numbers used here:
//!
//! ```text
//! XmlNode      { XmlElement element = 1; string text = 2; }
//! XmlElement   { repeated XmlNamespace namespace_declaration = 1;
//!                string namespace_uri = 2; string name = 3;
//!                repeated XmlAttribute attribute = 4; repeated XmlNode child = 5; }
//! XmlNamespace { string prefix = 1; string uri = 2; }
//! XmlAttribute { string namespace_uri = 1; string name = 2; string value = 3;
//!                uint32 resource_id = 5; Item compiled_item = 6; }
//! Item         { Reference ref = 1; Primitive prim = 7; }
//! Reference    { uint32 id = 2; string name = 3; }
//! Primitive    { int32 int_decimal_value = 6; uint32 int_hexadecimal_value = 7;
//!                bool boolean_value = 8; }
//! ```
//!
//! An `android:` attribute carries the resource id of its `attr` (from
//! `android.R.attr`) and, when it is not a plain string, the value compiled
//! as aapt2 compiles it: a reference (`@string/app_name`), a boolean, a
//! decimal integer or flags in hexadecimal. The source positions aapt2 adds
//! are left out (optional).

use super::proto::Message;

/// The `android:` namespace.
pub const ANDROID_NS: &str = "http://schemas.android.com/apk/res/android";

/// A compiled attribute value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Compiled {
    /// A resource reference: its id and its `type/name`.
    Reference(u32, String),
    /// `true` / `false`.
    Bool(bool),
    /// A decimal integer (also enum values such as `launchMode`).
    Int(i32),
    /// Flags (`configChanges`, `windowSoftInputMode`).
    Hex(u32),
}

impl Compiled {
    fn item(&self) -> Message {
        let prim = |m: Message| Message::new().message(7, &m);
        match self {
            Self::Reference(id, name) => Message::new().message(
                1,
                &Message::new().uint(2, u64::from(*id)).string_opt(3, name),
            ),
            Self::Bool(b) => prim(Message::new().bool(8, *b)),
            Self::Int(v) => prim(Message::new().int32(6, *v)),
            Self::Hex(v) => prim(Message::new().uint(7, u64::from(*v))),
        }
    }
}

/// One attribute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attribute {
    /// Namespace URI (empty for none, as `package`).
    pub namespace: &'static str,
    /// Local name.
    pub name: &'static str,
    /// The text value, as written in the XML.
    pub value: String,
    /// Resource id of the attribute (`android.R.attr.*`), 0 for none.
    pub resource_id: u32,
    /// The compiled value, when it is not a plain string.
    pub compiled: Option<Compiled>,
}

impl Attribute {
    /// An `android:` attribute with a plain string value.
    pub fn android(name: &'static str, id: u32, value: impl Into<String>) -> Self {
        Self {
            namespace: ANDROID_NS,
            name,
            value: value.into(),
            resource_id: id,
            compiled: None,
        }
    }

    /// An `android:` attribute with a compiled value.
    pub fn compiled(
        name: &'static str,
        id: u32,
        value: impl Into<String>,
        compiled: Compiled,
    ) -> Self {
        Self {
            compiled: Some(compiled),
            ..Self::android(name, id, value)
        }
    }

    /// An attribute without namespace (`package`).
    pub fn plain(name: &'static str, value: impl Into<String>) -> Self {
        Self {
            namespace: "",
            name,
            value: value.into(),
            resource_id: 0,
            compiled: None,
        }
    }

    fn encode(&self) -> Message {
        let mut m = Message::new()
            .string_opt(1, self.namespace)
            .string(2, self.name)
            .string_opt(3, &self.value);
        if self.resource_id != 0 {
            m = m.uint(5, u64::from(self.resource_id));
        }
        if let Some(c) = &self.compiled {
            m = m.message(6, &c.item());
        }
        m
    }
}

/// One element and its children.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    /// Namespace declarations `(prefix, uri)` on this element.
    pub namespaces: Vec<(&'static str, &'static str)>,
    /// Local name.
    pub name: &'static str,
    /// Attributes, in order.
    pub attributes: Vec<Attribute>,
    /// Child elements, in order.
    pub children: Vec<Element>,
}

impl Element {
    /// An element without attributes or children.
    pub fn new(name: &'static str) -> Self {
        Self {
            namespaces: Vec::new(),
            name,
            attributes: Vec::new(),
            children: Vec::new(),
        }
    }

    /// Adds an attribute.
    pub fn attr(mut self, attribute: Attribute) -> Self {
        self.attributes.push(attribute);
        self
    }

    /// Adds a child.
    pub fn child(mut self, child: Element) -> Self {
        self.children.push(child);
        self
    }

    /// The `XmlNode` holding this element.
    pub fn node(&self) -> Message {
        let mut e = Message::new();
        for (prefix, uri) in &self.namespaces {
            e = e.message(1, &Message::new().string(1, prefix).string(2, uri));
        }
        e = e.string(3, self.name);
        for a in &self.attributes {
            e = e.message(4, &a.encode());
        }
        for c in &self.children {
            e = e.message(5, &c.node());
        }
        Message::new().message(1, &e)
    }

    /// The element as text XML (for reading and for the tests; the bundle
    /// holds [`node`](Self::node)).
    pub fn to_text(&self) -> String {
        let mut out = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
        self.write_text(&mut out, 0);
        out
    }

    fn write_text(&self, out: &mut String, depth: usize) {
        let pad = "  ".repeat(depth);
        out.push_str(&pad);
        out.push('<');
        out.push_str(self.name);
        for (prefix, uri) in &self.namespaces {
            out.push_str(&format!(" xmlns:{prefix}=\"{}\"", crate::xml::escape(uri)));
        }
        for a in &self.attributes {
            let prefix = if a.namespace == ANDROID_NS {
                "android:"
            } else {
                ""
            };
            out.push_str(&format!(
                " {prefix}{}=\"{}\"",
                a.name,
                crate::xml::escape(&a.value)
            ));
        }
        if self.children.is_empty() {
            out.push_str("/>\n");
            return;
        }
        out.push_str(">\n");
        for c in &self.children {
            c.write_text(out, depth + 1);
        }
        out.push_str(&pad);
        out.push_str("</");
        out.push_str(self.name);
        out.push_str(">\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `<uses-permission android:name="android.permission.INTERNET"/>` as
    /// aapt2 2.20 writes it with `link --proto-format` (source positions
    /// removed), worked out by hand from the field table above:
    ///
    /// ```text
    /// 0a 67                 XmlNode.element, 103 bytes
    ///   1a 0f "uses-permission"        XmlElement.name
    ///   22 54                          XmlElement.attribute, 84 bytes
    ///     0a 2a "http://schemas.android.com/apk/res/android"
    ///     12 04 "name"
    ///     1a 1b "android.permission.INTERNET"
    ///     28 83 80 84 08               resource_id 0x01010003
    /// ```
    #[test]
    fn a_small_node_encodes_to_the_known_bytes() {
        let node = Element::new("uses-permission")
            .attr(Attribute::android(
                "name",
                0x0101_0003,
                "android.permission.INTERNET",
            ))
            .node()
            .into_bytes();
        let mut expected = vec![0x0a, 0x67, 0x1a, 0x0f];
        expected.extend_from_slice(b"uses-permission");
        expected.extend_from_slice(&[0x22, 0x54, 0x0a, 0x2a]);
        expected.extend_from_slice(ANDROID_NS.as_bytes());
        expected.extend_from_slice(&[0x12, 0x04]);
        expected.extend_from_slice(b"name");
        expected.extend_from_slice(&[0x1a, 0x1b]);
        expected.extend_from_slice(b"android.permission.INTERNET");
        expected.extend_from_slice(&[0x28, 0x83, 0x80, 0x84, 0x08]);
        assert_eq!(node, expected);
    }

    #[test]
    fn compiled_values_use_the_item_fields() {
        // hasCode="false": compiled_item { prim { boolean_value: false } }.
        let a =
            Attribute::compiled("hasCode", 0x0101_000c, "false", Compiled::Bool(false)).encode();
        assert!(a
            .as_bytes()
            .ends_with(&[0x32, 0x04, 0x3a, 0x02, 0x40, 0x00]));
        // label="@string/app_name": compiled_item { ref { id, name } }.
        let r = Compiled::Reference(0x7f01_0000, "string/app_name".into())
            .item()
            .into_bytes();
        assert_eq!(&r[..2], &[0x0a, 0x17]);
        assert_eq!(&r[2..8], &[0x10, 0x80, 0x80, 0x84, 0xf8, 0x07]);
        // configChanges flags: int_hexadecimal_value (field 7).
        let h = Compiled::Hex(0x10).item().into_bytes();
        assert_eq!(h, [0x3a, 0x02, 0x38, 0x10]);
    }
}
