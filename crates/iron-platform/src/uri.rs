//! URI references: the five components of RFC 3986 (scheme,
//! authority, path, query, fragment), percent-encoding chosen per component,
//! and `application/x-www-form-urlencoded` queries as browsers read and
//! write them. No third-party code; text is UTF-8 throughout.
//!
//! [`Uri`] keeps every component as it was written (still encoded), so
//! parsing and printing give the same text back. Decoding happens where a
//! value is read: [`Uri::path_segments`], [`form_decode`], [`percent_decode`].

use std::fmt;

/// Why a text is not a URI reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum UriError {
    /// A space, an ASCII control or one of `"<>\^`{|}`.
    InvalidCharacter(char),
    /// The text before the first `:` is not a scheme (a letter, then letters,
    /// digits, `+`, `-` or `.`), and a relative reference cannot have a `:`
    /// in its first segment.
    InvalidScheme,
    /// The port is not a number from 0 to 65535.
    InvalidPort,
    /// A `[` host without its closing `]`.
    InvalidHost,
    /// The decoded bytes are not UTF-8.
    InvalidUtf8,
    /// Longer than [`MAX_URI_LEN`].
    TooLong,
}

impl fmt::Display for UriError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidCharacter(c) => write!(f, "character not allowed in a URI: {c:?}"),
            Self::InvalidScheme => f.write_str("malformed URI scheme"),
            Self::InvalidPort => f.write_str("URI port is not a number from 0 to 65535"),
            Self::InvalidHost => f.write_str("URI host literal without its closing ']'"),
            Self::InvalidUtf8 => f.write_str("percent-decoded bytes are not UTF-8"),
            Self::TooLong => f.write_str("URI too long"),
        }
    }
}

impl std::error::Error for UriError {}

/// Longest text [`Uri::parse`] accepts, in bytes.
pub const MAX_URI_LEN: usize = 64 * 1024;

/// A URI reference: absolute (`app://host/path?q#f`) or relative
/// (`/path?q`). Components are stored encoded, exactly as written.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Uri {
    scheme: Option<String>,
    authority: Option<String>,
    path: String,
    query: Option<String>,
    fragment: Option<String>,
}

impl Uri {
    /// Splits `text` into its components (RFC 3986, appendix B), checking
    /// the scheme, the port and the characters. Non-ASCII text is accepted
    /// as written (an IRI); encode it with [`percent_encode`] to build a
    /// strictly ASCII URI.
    pub fn parse(text: &str) -> Result<Self, UriError> {
        if text.len() > MAX_URI_LEN {
            return Err(UriError::TooLong);
        }
        if let Some(bad) = text.chars().find(|c| {
            c.is_ascii_control()
                || *c == ' '
                || matches!(c, '"' | '<' | '>' | '\\' | '^' | '`' | '{' | '|' | '}')
        }) {
            return Err(UriError::InvalidCharacter(bad));
        }
        let (rest, fragment) = split_once_owned(text, '#');
        let (rest, query) = split_once_owned(rest, '?');
        let first_delimiter = rest.find('/').unwrap_or(rest.len());
        let (scheme, rest) = match rest.find(':') {
            Some(colon) if colon < first_delimiter => {
                let (scheme, after) = rest.split_at(colon);
                if !is_scheme(scheme) {
                    return Err(UriError::InvalidScheme);
                }
                (
                    Some(scheme.to_ascii_lowercase()),
                    after.get(1..).unwrap_or(""),
                )
            }
            _ => (None, rest),
        };
        let (authority, path) = match rest.strip_prefix("//") {
            Some(after) => {
                let end = after.find('/').unwrap_or(after.len());
                let (authority, path) = after.split_at(end);
                (Some(authority.to_owned()), path)
            }
            None => (None, rest),
        };
        let uri = Self {
            scheme,
            authority,
            path: path.to_owned(),
            query,
            fragment,
        };
        // Validates the port and the host literal now, not on first read.
        uri.split_authority()?;
        Ok(uri)
    }

    /// The scheme in lowercase (`app`, `https`), or `None` for a relative
    /// reference.
    pub fn scheme(&self) -> Option<&str> {
        self.scheme.as_deref()
    }
    /// `userinfo@host:port` as written, if the URI has an authority.
    pub fn authority(&self) -> Option<&str> {
        self.authority.as_deref()
    }
    /// The host (an IPv6 literal keeps its brackets).
    pub fn host(&self) -> Option<&str> {
        self.split_authority().ok().flatten().map(|(host, _)| host)
    }
    /// The port, if the authority names one.
    pub fn port(&self) -> Option<u16> {
        self.split_authority()
            .ok()
            .flatten()
            .and_then(|(_, port)| port)
    }
    /// The path as written (still encoded); empty when there is none.
    pub fn path(&self) -> &str {
        &self.path
    }
    /// The query as written, without the `?`.
    pub fn query(&self) -> Option<&str> {
        self.query.as_deref()
    }
    /// The fragment as written, without the `#`.
    pub fn fragment(&self) -> Option<&str> {
        self.fragment.as_deref()
    }
    /// The decoded segments of the path, after its leading `/`. A segment
    /// whose bytes are not UTF-8 is given as written.
    pub fn path_segments(&self) -> impl Iterator<Item = String> + '_ {
        let path = self.path.strip_prefix('/').unwrap_or(&self.path);
        let empty = self.path.is_empty();
        path.split('/')
            .filter(move |_| !empty)
            .map(|segment| percent_decode(segment).unwrap_or_else(|_| segment.to_owned()))
    }
    /// The decoded name/value pairs of the query (see [`form_decode`]).
    pub fn query_pairs(&self) -> Vec<(String, String)> {
        self.query.as_deref().map(form_decode).unwrap_or_default()
    }
    /// The value of the first query pair named `name`, decoded.
    pub fn query_value(&self, name: &str) -> Option<String> {
        self.query_pairs()
            .into_iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value)
    }

    /// `(host, port)` of the authority, after any `userinfo@`.
    fn split_authority(&self) -> Result<Option<(&str, Option<u16>)>, UriError> {
        let Some(authority) = self.authority.as_deref() else {
            return Ok(None);
        };
        let host_port = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
        let (host, port) = if host_port.starts_with('[') {
            let end = host_port.find(']').ok_or(UriError::InvalidHost)?;
            let (host, after) = host_port.split_at(end + 1);
            (host, after.strip_prefix(':'))
        } else {
            match host_port.rsplit_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (host_port, None),
            }
        };
        let port = match port {
            None | Some("") => None,
            Some(digits) if digits.bytes().all(|b| b.is_ascii_digit()) => {
                Some(digits.parse::<u16>().map_err(|_| UriError::InvalidPort)?)
            }
            Some(_) => return Err(UriError::InvalidPort),
        };
        Ok(Some((host, port)))
    }
}

impl fmt::Display for Uri {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(scheme) = &self.scheme {
            write!(f, "{scheme}:")?;
        }
        if let Some(authority) = &self.authority {
            write!(f, "//{authority}")?;
        }
        f.write_str(&self.path)?;
        if let Some(query) = &self.query {
            write!(f, "?{query}")?;
        }
        if let Some(fragment) = &self.fragment {
            write!(f, "#{fragment}")?;
        }
        Ok(())
    }
}

impl std::str::FromStr for Uri {
    type Err = UriError;
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

/// `(before, Some(after))` at the first `separator`, `(text, None)` without one.
fn split_once_owned(text: &str, separator: char) -> (&str, Option<String>) {
    match text.split_once(separator) {
        Some((before, after)) => (before, Some(after.to_owned())),
        None => (text, None),
    }
}

/// `ALPHA *( ALPHA / DIGIT / "+" / "-" / "." )`.
fn is_scheme(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// Which characters stay as they are when a value goes into a component.
/// The unreserved ones (`A-Z a-z 0-9 - . _ ~`) never change; every other
/// byte becomes `%XX` unless the set allows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncodeSet {
    /// A value that must stay one piece anywhere: only unreserved characters
    /// remain (a path segment, a query value written by hand).
    Component,
    /// A path: also `/`, `:`, `@` and the sub-delimiters `!$&'()*+,;=`.
    Path,
    /// One path segment: like [`EncodeSet::Path`] without `/`.
    Segment,
    /// A query: like [`EncodeSet::Path`] plus `?`. `#` is encoded.
    Query,
    /// A fragment: same characters as [`EncodeSet::Query`].
    Fragment,
}

impl EncodeSet {
    fn keeps(self, byte: u8) -> bool {
        let unreserved = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~');
        let sub_delimiter = matches!(
            byte,
            b'!' | b'$' | b'&' | b'\'' | b'(' | b')' | b'*' | b'+' | b',' | b';' | b'='
        );
        unreserved
            || match self {
                Self::Component => false,
                Self::Segment => sub_delimiter || matches!(byte, b':' | b'@'),
                Self::Path => sub_delimiter || matches!(byte, b':' | b'@' | b'/'),
                Self::Query | Self::Fragment => {
                    sub_delimiter || matches!(byte, b':' | b'@' | b'/' | b'?')
                }
            }
    }
}

fn hex_digit(value: u8) -> char {
    char::from_digit(u32::from(value & 0x0f), 16).map_or('0', |c| c.to_ascii_uppercase())
}

fn push_escaped(out: &mut String, byte: u8) {
    out.push('%');
    out.push(hex_digit(byte >> 4));
    out.push(hex_digit(byte));
}

/// `text` with every byte the set does not keep written as `%XX`
/// (uppercase hex, UTF-8 bytes).
pub fn percent_encode(text: &str, set: EncodeSet) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if set.keeps(byte) {
            out.push(char::from(byte));
        } else {
            push_escaped(&mut out, byte);
        }
    }
    out
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn decode_bytes(text: &str, plus_is_space: bool) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while let Some(&byte) = bytes.get(index) {
        let escaped = (byte == b'%')
            .then(|| {
                let high = hex_value(*bytes.get(index + 1)?)?;
                let low = hex_value(*bytes.get(index + 2)?)?;
                Some((high << 4) | low)
            })
            .flatten();
        match escaped {
            Some(value) => {
                out.push(value);
                index += 3;
            }
            None => {
                out.push(if plus_is_space && byte == b'+' {
                    b' '
                } else {
                    byte
                });
                index += 1;
            }
        }
    }
    out
}

/// `text` with every `%XX` turned back into its byte. A `%` not followed by
/// two hex digits stays as written, as browsers do; the result must be UTF-8.
pub fn percent_decode(text: &str) -> Result<String, UriError> {
    String::from_utf8(decode_bytes(text, false)).map_err(|_| UriError::InvalidUtf8)
}

/// The name/value pairs of an `application/x-www-form-urlencoded` text
/// (a query without its `?`): split at `&`, then at the first `=`; `+` is a
/// space; `%XX` is decoded, and bytes that are not UTF-8 become U+FFFD.
/// Empty pieces (`a&&b`) are skipped; a name alone has an empty value.
pub fn form_decode(text: &str) -> Vec<(String, String)> {
    let decode = |part: &str| String::from_utf8_lossy(&decode_bytes(part, true)).into_owned();
    text.split('&')
        .filter(|piece| !piece.is_empty())
        .map(|piece| match piece.split_once('=') {
            Some((name, value)) => (decode(name), decode(value)),
            None => (decode(piece), String::new()),
        })
        .collect()
}

/// Writes pairs as `application/x-www-form-urlencoded`: letters, digits and
/// `*-._` stay, a space becomes `+`, every other byte `%XX`.
pub fn form_encode<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let encode = |out: &mut String, part: &str| {
        for byte in part.bytes() {
            match byte {
                b' ' => out.push('+'),
                b'*' | b'-' | b'.' | b'_' => out.push(char::from(byte)),
                _ if byte.is_ascii_alphanumeric() => out.push(char::from(byte)),
                _ => push_escaped(out, byte),
            }
        }
    };
    let mut out = String::new();
    for (index, (name, value)) in pairs.into_iter().enumerate() {
        if index > 0 {
            out.push('&');
        }
        encode(&mut out, name);
        out.push('=');
        encode(&mut out, value);
    }
    out
}
